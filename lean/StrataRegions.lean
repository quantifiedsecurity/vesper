/-
  Strata regions (design §15.2): a Lean model of the source region rules that
  the Vesper checker implements (`src/regions.rs`, `src/regions/check.rs`).

  Model. A first-order expression language with lexical region blocks.
  Region labels are de Bruijn levels: inside `n` enclosing blocks the live
  labels are `0 .. n-1`, and a block opened there binds label `n`. The store
  is a stack of regions, one per live label, each an append-only list of
  payload values; a handle `loc r a` names payload `a` of region `r`.

  * `region e` pushes an empty region, runs `e`, and pops (frees) it:
    lexical lifetimes.
  * `box r e` appends the value of `e` to region `r`; `get r e` reads a
    handle, and the operation's label must be the handle's region (branding,
    E0792).
  * [T-RegionScope] (E0791): the type of a block's result is well formed
    without the block's own label, so no handle into the freed region can
    leave it.
  * [T-RegionAlloc] (E0401/E0797): `box r` and `get r` need `r` live, and a
    type `box r t` may only name a live label.

  The evaluator is total (fuel) and reports `wrong` for every unsafe access:
  a label that is not live, a handle of another region, a payload that does
  not exist, or an operand of the wrong shape. A use of a handle after its
  region ended reaches one of these, or, worse, silently reads a *later*
  region that reuses the label; `dangling_reads_the_next_region` shows the
  second case for an untypeable program.

  Results (all without `sorry`, `admit` or new axioms):
  * `soundness`: a well-typed expression never evaluates to `wrong`; its
    value has its type in the final store, and the final store extends the
    initial one with the same live regions (every region opened inside was
    freed again, `lexical_lifetimes`).
  * `escape_freedom`: the value of a well-typed region block holds no handle
    into the freed region (every handle label is below the block's label).
  * `escaping_box_rejected`, `cross_region_rejected`: the escape and branding
    rules reject the programs the checker rejects with E0791 and E0792.

  This is a theorem about this model of the rules, not about the Rust
  checker, the evaluator, the JIT or the generated runtime. The separate
  graph model below treats label substitution, take, set and the safety
  condition at a watermark. Neither model accounts for byte bounds.
-/
namespace Vesper.StrataRegions

/-- Payload types: natural numbers and handles into region `r`. -/
inductive Ty where
  | nat
  | box (r : Nat) (t : Ty)
  deriving DecidableEq, Repr

/-- `t` names only labels below `n` (the live regions). -/
def Ty.wf (n : Nat) : Ty → Prop
  | .nat => True
  | .box r t => r < n ∧ t.wf n

inductive Expr where
  | lit (k : Nat)
  | var (i : Nat)
  | add (a b : Expr)
  | letE (a b : Expr)
  | region (body : Expr)
  | box (r : Nat) (a : Expr)
  | get (r : Nat) (a : Expr)
  deriving Repr

inductive Val where
  | nat (k : Nat)
  | loc (r a : Nat)
  deriving DecidableEq, Repr

/-- A stack of regions, one per live label; each an append-only payload list. -/
abbrev Store := List (List Val)

def lookup (st : Store) (r a : Nat) : Option Val :=
  (st[r]?).bind (fun region => region[a]?)

inductive Res where
  | ok (v : Val) (st : Store)
  | wrong
  deriving DecidableEq, Repr

/-- Fuel-bounded evaluator: `none` when fuel runs out. -/
def eval : Nat → List Val → Store → Expr → Option Res
  | 0, _, _, _ => none
  | fuel + 1, env, st, e =>
    match e with
    | .lit k => some (.ok (.nat k) st)
    | .var i =>
      match env[i]? with
      | some v => some (.ok v st)
      | none => some .wrong
    | .add a b =>
      match eval fuel env st a with
      | some (.ok (.nat x) st1) =>
        match eval fuel env st1 b with
        | some (.ok (.nat y) st2) => some (.ok (.nat (x + y)) st2)
        | some (.ok _ _) => some .wrong
        | other => other
      | some (.ok _ _) => some .wrong
      | other => other
    | .letE a b =>
      match eval fuel env st a with
      | some (.ok v st1) => eval fuel (v :: env) st1 b
      | other => other
    | .region body =>
      match eval fuel env (st ++ [[]]) body with
      | some (.ok v st1) => some (.ok v (st1.take st.length))
      | other => other
    | .box r a =>
      match eval fuel env st a with
      | some (.ok v st1) =>
        match st1[r]? with
        | some region => some (.ok (.loc r region.length) (st1.set r (region ++ [v])))
        | none => some .wrong
      | other => other
    | .get r a =>
      match eval fuel env st a with
      | some (.ok (.loc r' addr) st1) =>
        if r' = r then
          match lookup st1 r addr with
          | some v => some (.ok v st1)
          | none => some .wrong
        else some .wrong
      | some (.ok _ _) => some .wrong
      | other => other

/-- Typing: `HasTy n Γ e t` with `n` live region labels. -/
inductive HasTy : Nat → List Ty → Expr → Ty → Prop where
  | lit : HasTy n Γ (.lit k) .nat
  | var : Γ[i]? = some t → HasTy n Γ (.var i) t
  | add : HasTy n Γ a .nat → HasTy n Γ b .nat → HasTy n Γ (.add a b) .nat
  | letE : HasTy n Γ a s → HasTy n (s :: Γ) b t → HasTy n Γ (.letE a b) t
  /-- [T-RegionScope]: the result type must not mention label `n`. -/
  | region : HasTy (n + 1) Γ body t → t.wf n → HasTy n Γ (.region body) t
  /-- [T-RegionAlloc]: allocation needs the live capability `r`. -/
  | box : r < n → HasTy n Γ a t → HasTy n Γ (.box r a) (.box r t)
  | get : HasTy n Γ a (.box r t) → HasTy n Γ (.get r a) t

/-- Semantic value typing in a store, by recursion on the type. -/
def ValTy (st : Store) : Val → Ty → Prop
  | .nat _, .nat => True
  | .loc r a, .box r' t => r = r' ∧ ∃ v, lookup st r a = some v ∧ ValTy st v t
  | _, _ => False

def EnvTy (st : Store) (env : List Val) (Γ : List Ty) : Prop :=
  ∀ (i : Nat) (t : Ty), Γ[i]? = some t → ∃ v, env[i]? = some v ∧ ValTy st v t

/-- Every payload of `st` is still there, unchanged, in `st'`. -/
def Sub (st st' : Store) : Prop :=
  ∀ r a v, lookup st r a = some v → lookup st' r a = some v

/-- `st'` extends `st` and has the same live regions. -/
def Ext (st st' : Store) : Prop := st'.length = st.length ∧ Sub st st'

theorem Sub.refl (st : Store) : Sub st st := fun _ _ _ h => h

theorem Sub.trans {a b c : Store} (h1 : Sub a b) (h2 : Sub b c) : Sub a c :=
  fun r x v h => h2 r x v (h1 r x v h)

theorem Ext.refl (st : Store) : Ext st st := ⟨rfl, Sub.refl st⟩

theorem Ext.trans {a b c : Store} (h1 : Ext a b) (h2 : Ext b c) : Ext a c :=
  ⟨h2.1.trans h1.1, Sub.trans h1.2 h2.2⟩

theorem ValTy.mono {st st' : Store} (h : Sub st st') :
    ∀ (t : Ty) (v : Val), ValTy st v t → ValTy st' v t
  | .nat, .nat _, _ => trivial
  | .nat, .loc _ _, hv => by simp [ValTy] at hv
  | .box _ _, .nat _, hv => by simp [ValTy] at hv
  | .box r' t, .loc r a, hv => by
    obtain ⟨hr, w, hl, hw⟩ := hv
    exact ⟨hr, w, h r a w hl, ValTy.mono h t w hw⟩

theorem EnvTy.mono {st st' : Store} (h : Sub st st') {env : List Val} {Γ : List Ty}
    (he : EnvTy st env Γ) : EnvTy st' env Γ := by
  intro i t hi
  obtain ⟨v, hv, ht⟩ := he i t hi
  exact ⟨v, hv, ValTy.mono h t v ht⟩

theorem EnvTy.cons {st : Store} {env : List Val} {Γ : List Ty} {v : Val} {s : Ty}
    (he : EnvTy st env Γ) (hv : ValTy st v s) : EnvTy st (v :: env) (s :: Γ) := by
  intro i t hi
  cases i with
  | zero =>
    simp at hi
    subst hi
    exact ⟨v, rfl, hv⟩
  | succ i =>
    simp at hi
    obtain ⟨w, hw, ht⟩ := he i t hi
    exact ⟨w, by simpa using hw, ht⟩

/-- A handle names a live label. -/
theorem lookup_lt {st : Store} {r a : Nat} {v : Val} (h : lookup st r a = some v) :
    r < st.length := by
  unfold lookup at h
  cases hr : st[r]? with
  | none => simp [hr] at h
  | some _ => exact (List.getElem?_eq_some_iff.mp hr).1

/-- Opening a region keeps every existing payload. -/
theorem sub_push (st : Store) : Sub st (st ++ [[]]) := by
  intro r a v h
  have hr := lookup_lt h
  unfold lookup at *
  rw [List.getElem?_append_left hr]
  exact h

/-- Freeing the top region keeps the payloads of every older region. -/
theorem lookup_take {st : Store} {n r a : Nat} (hr : r < n) :
    lookup (st.take n) r a = lookup st r a := by
  unfold lookup
  rw [List.getElem?_take, ite_eq_left hr]

/-- A value typed by a type over labels below `n` keeps its type when the
regions from `n` up are freed. -/
theorem ValTy.take {st : Store} {n : Nat} :
    ∀ (t : Ty) (v : Val), t.wf n → ValTy st v t → ValTy (st.take n) v t
  | .nat, .nat _, _, _ => trivial
  | .nat, .loc _ _, _, hv => by simp [ValTy] at hv
  | .box _ _, .nat _, _, hv => by simp [ValTy] at hv
  | .box r' t, .loc r a, hwf, hv => by
    obtain ⟨hr, w, hl, hw⟩ := hv
    subst hr
    refine ⟨rfl, w, ?_, ValTy.take t w hwf.2 hw⟩
    rw [lookup_take hwf.1]
    exact hl

/-- Appending to region `r` keeps every payload. -/
theorem sub_append {st : Store} {r : Nat} {region : List Val} (hr : st[r]? = some region)
    (v : Val) : Sub st (st.set r (region ++ [v])) := by
  intro r' a w h
  unfold lookup at *
  by_cases he : r' = r
  · subst he
    rw [List.getElem?_set_self (List.getElem?_eq_some_iff.mp hr).1]
    rw [hr] at h
    simp only [Option.bind_some] at h ⊢
    have ha : a < region.length := (List.getElem?_eq_some_iff.mp h).1
    rw [List.getElem?_append_left ha]
    exact h
  · rw [List.getElem?_set_ne (Ne.symm he)]
    exact h

theorem lookup_appended {st : Store} {r : Nat} {region : List Val}
    (hr : st[r]? = some region) (v : Val) :
    lookup (st.set r (region ++ [v])) r region.length = some v := by
  unfold lookup
  rw [List.getElem?_set_self (List.getElem?_eq_some_iff.mp hr).1]
  simp

/-- **Soundness.** A well-typed expression, run in a store with its `n`
live regions and a well-typed environment, never goes wrong. Its value has
its type, and the final store extends the initial one with the same live
regions. -/
theorem soundness :
    ∀ (fuel : Nat) {n : Nat} {Γ : List Ty} {e : Expr} {t : Ty} {env : List Val}
      {st : Store} {res : Res},
      HasTy n Γ e t → st.length = n → EnvTy st env Γ → eval fuel env st e = some res →
      ∃ v st', res = .ok v st' ∧ Ext st st' ∧ ValTy st' v t := by
  intro fuel
  induction fuel with
  | zero => intro _ _ _ _ _ _ _ _ _ _ h; simp [eval] at h
  | succ fuel ih =>
    intro n Γ e t env st res ht hn he hev
    cases ht with
    | lit =>
      simp [eval] at hev
      subst hev
      exact ⟨_, _, rfl, Ext.refl st, trivial⟩
    | var hi =>
      obtain ⟨v, hv, hvt⟩ := he _ _ hi
      simp [eval, hv] at hev
      subst hev
      exact ⟨v, st, rfl, Ext.refl st, hvt⟩
    | add ha hb =>
      simp only [eval] at hev
      cases h1 : eval fuel env st _ with
      | none => rw [h1] at hev; simp at hev
      | some r1 =>
        obtain ⟨v1, st1, rfl, hx1, hv1⟩ := ih ha hn he h1
        cases v1 with
        | loc _ _ => simp [ValTy] at hv1
        | nat x =>
          rw [h1] at hev
          simp only at hev
          have he1 := EnvTy.mono hx1.2 he
          cases h2 : eval fuel env st1 _ with
          | none => rw [h2] at hev; simp at hev
          | some r2 =>
            obtain ⟨v2, st2, rfl, hx2, hv2⟩ := ih hb (hx1.1.trans hn) he1 h2
            cases v2 with
            | loc _ _ => simp [ValTy] at hv2
            | nat y =>
              rw [h2] at hev
              simp at hev
              subst hev
              exact ⟨_, st2, rfl, Ext.trans hx1 hx2, trivial⟩
    | letE ha hb =>
      simp only [eval] at hev
      cases h1 : eval fuel env st _ with
      | none => rw [h1] at hev; simp at hev
      | some r1 =>
        obtain ⟨v1, st1, rfl, hx1, hv1⟩ := ih ha hn he h1
        rw [h1] at hev
        simp only at hev
        have he1 := EnvTy.cons (EnvTy.mono hx1.2 he) hv1
        obtain ⟨v, st', rfl, hx, hv⟩ := ih hb (hx1.1.trans hn) he1 hev
        exact ⟨v, st', rfl, Ext.trans hx1 hx, hv⟩
    | region hb hwf =>
      simp only [eval] at hev
      cases h1 : eval fuel env (st ++ [[]]) _ with
      | none => rw [h1] at hev; simp at hev
      | some r1 =>
        have hn' : (st ++ [[]]).length = n + 1 := by simp [hn]
        obtain ⟨v1, st1, rfl, hx1, hv1⟩ :=
          ih hb hn' (EnvTy.mono (sub_push st) he) h1
        rw [h1] at hev
        simp at hev
        obtain ⟨rfl, rfl⟩ := hev
        refine ⟨v1, st1.take st.length, rfl, ⟨?_, ?_⟩, ?_⟩
        · simp [hx1.1]
        · intro r a w h
          have hr := lookup_lt h
          rw [lookup_take hr]
          exact hx1.2 r a w (sub_push st r a w h)
        · rw [hn]
          exact ValTy.take _ v1 hwf hv1
    | box hr ha =>
      rename_i r a t
      simp only [eval] at hev
      cases h1 : eval fuel env st _ with
      | none => rw [h1] at hev; simp at hev
      | some r1 =>
        obtain ⟨v1, st1, rfl, hx1, hv1⟩ := ih ha hn he h1
        rw [h1] at hev
        simp only at hev
        have hlt : r < st1.length := by rw [hx1.1, hn]; exact hr
        cases hreg : st1[r]? with
        | none => simp at hreg; omega
        | some region =>
          rw [hreg] at hev
          simp at hev
          subst hev
          have hs := sub_append hreg v1
          refine ⟨_, _, rfl, ⟨?_, Sub.trans hx1.2 hs⟩, ?_⟩
          · simp [hx1.1]
          · exact ⟨rfl, v1, lookup_appended hreg v1, ValTy.mono hs _ v1 hv1⟩
    | get ha =>
      simp only [eval] at hev
      cases h1 : eval fuel env st _ with
      | none => rw [h1] at hev; simp at hev
      | some r1 =>
        obtain ⟨v1, st1, rfl, hx1, hv1⟩ := ih ha hn he h1
        cases v1 with
        | nat _ => simp [ValTy] at hv1
        | loc r a =>
          obtain ⟨rfl, w, hl, hw⟩ := hv1
          rw [h1] at hev
          simp [hl] at hev
          subst hev
          exact ⟨w, st1, rfl, hx1, hw⟩

/-- Lexical lifetimes: running a well-typed program leaves exactly the
regions that were live before; every region opened inside it was freed. -/
theorem lexical_lifetimes {fuel n : Nat} {Γ : List Ty} {e : Expr} {t : Ty} {env : List Val}
    {st st' : Store} {v : Val} (ht : HasTy n Γ e t) (hn : st.length = n)
    (he : EnvTy st env Γ) (hev : eval fuel env st e = some (.ok v st')) :
    st'.length = n := by
  obtain ⟨_, _, h, hx, _⟩ := soundness fuel ht hn he hev
  cases h
  exact hx.1.trans hn

/-- Never goes wrong. -/
theorem never_wrong {fuel n : Nat} {Γ : List Ty} {e : Expr} {t : Ty} {env : List Val}
    {st : Store} (ht : HasTy n Γ e t) (hn : st.length = n) (he : EnvTy st env Γ) :
    eval fuel env st e ≠ some .wrong := by
  intro h
  obtain ⟨_, _, h', _, _⟩ := soundness fuel ht hn he h
  cases h'

/-- Every handle in a value of a type over labels below `n`. -/
def Val.below (n : Nat) : Val → Prop
  | .nat _ => True
  | .loc r _ => r < n

/-- **Escape freedom** ([T-RegionScope]). The value of a well-typed region
block opened with `n` live regions holds no handle into the block's region
(label `n`), which the block freed. -/
theorem escape_freedom {fuel n : Nat} {Γ : List Ty} {body : Expr} {t : Ty} {env : List Val}
    {st st' : Store} {v : Val} (ht : HasTy n Γ (.region body) t) (hn : st.length = n)
    (he : EnvTy st env Γ) (hev : eval fuel env st (.region body) = some (.ok v st')) :
    v.below n := by
  obtain ⟨_, _, h, hx, hv⟩ := soundness fuel ht hn he hev
  cases h
  cases v with
  | nat _ => trivial
  | loc r a =>
    cases t with
    | nat => simp [ValTy] at hv
    | box r' t =>
      obtain ⟨rfl, w, hl, _⟩ := hv
      have := lookup_lt hl
      rw [hx.1, hn] at this
      exact this

/-- The program `let b = region { box 0 1 } in region { let _ = box 0 2 in get 0 b }`
lets a handle escape its block (E0791). -/
def escapingProgram : Expr :=
  .letE (.region (.box 0 (.lit 1)))
    (.region (.letE (.box 0 (.lit 2)) (.get 0 (.var 1))))

/-- Without the escape rule the dangling handle silently reads the payload
of the next region that reuses label 0: a use after free that no run-time
check of this store catches. -/
theorem dangling_reads_the_next_region :
    eval 10 [] [] escapingProgram = some (.ok (.nat 2) []) := by
  decide

/-- The checker rejects it: the first block's result type mentions its own
label. -/
theorem escaping_box_rejected : ∀ t, ¬ HasTy 0 [] escapingProgram t := by
  intro t h
  cases h with
  | letE ha _ =>
    cases ha with
    | region hb hwf =>
      cases hb with
      | box _ _ => exact absurd hwf.1 (Nat.lt_irrefl 0)

/-- Branding (E0792): a box of region 0 is not accepted by an operation of
region 1. -/
theorem cross_region_rejected :
    ∀ t, ¬ HasTy 0 [] (.region (.region (.get 1 (.box 0 (.lit 7))))) t := by
  intro t h
  cases h with
  | region hb _ =>
    cases hb with
    | region hb' _ =>
      cases hb' with
      | get ha => cases ha

/-- An accepted program: nested blocks, the inner one reading a box of the
outer one, evaluate to its value. -/
def nestedProgram : Expr :=
  .region (.letE (.box 0 (.lit 40))
    (.region (.letE (.box 1 (.lit 2)) (.add (.get 0 (.var 1)) (.get 1 (.var 0))))))

theorem nested_typed : HasTy 0 [] nestedProgram .nat := by
  unfold nestedProgram
  refine .region (.letE (.box (by decide) .lit)
    (.region (.letE (.box (by decide) .lit)
      (.add (.get (.var rfl)) (.get (.var rfl)))) trivial)) trivial

theorem nested_runs : eval 20 [] [] nestedProgram = some (.ok (.nat 42) []) := by
  decide

/- SYS-02. A watermark cuts one region at an allocation boundary.
   An edge represents any stored handle, including a collection's backing
   allocation. Thus growing old storage into the discarded suffix creates
   an edge subject to exactly the same check as an explicit set. -/
structure Address where
  region : Nat
  slot : Nat
  deriving DecidableEq

structure Cell where
  edges : List Address
  linear : Bool

abbrev Heap := Nat → List (Option Cell)

def readCell (heap : Heap) (a : Address) : Option Cell :=
  (heap a.region)[a.slot]?.join

structure Watermark where
  region : Nat
  floor : Nat

def Retained (m : Watermark) (a : Address) : Prop :=
  a.region = m.region → a.slot < m.floor

def rewind (heap : Heap) (m : Watermark) : Heap :=
  fun r => if r = m.region then (heap r).take m.floor else heap r

-- Return values, post-call locals, mutable outputs and handler state all
-- contribute roots. Cycles need no special traversal bound.
structure Context where
  result : List Address
  locals : List Address
  outputs : List Address
  handlers : List Address

def Context.roots (ctx : Context) :=
  ctx.result ++ ctx.locals ++ ctx.outputs ++ ctx.handlers

inductive Reachable (ctx : Context) (heap : Heap) : Address → Prop where
  | root {a} : a ∈ ctx.roots → Reachable ctx heap a
  | edge {a b c} : Reachable ctx heap a → readCell heap a = some c →
      b ∈ c.edges → Reachable ctx heap b

-- These are local obligations, checked without computing the transitive
-- closure. The linear check covers even unreachable, abandoned payloads.
structure CanRewind (ctx : Context) (heap : Heap) (m : Watermark) : Prop where
  roots : ∀ a ∈ ctx.roots, Retained m a
  stores : ∀ a c, Retained m a → readCell heap a = some c → ∀ b ∈ c.edges, Retained m b
  obligations : ∀ a c, readCell heap a = some c → c.linear = true → Retained m a

-- A finite static approximation needs only two ages for each possible
-- reference. At a branch join, include facts from both predecessors.
-- A young-to-young edge is harmless if no root or retained cell points in.
inductive Age where
  | retained
  | young
  deriving DecidableEq

def age (m : Watermark) (a : Address) : Age :=
  if a.region = m.region ∧ m.floor ≤ a.slot then .young else .retained

structure Summary where
  roots : List Age
  edges : List (Age × Age)
  linear : List Age

structure Covers (s : Summary) (m : Watermark) (ctx : Context) (heap : Heap) : Prop where
  roots : ∀ a ∈ ctx.roots, age m a ∈ s.roots
  edges : ∀ a c, readCell heap a = some c → ∀ b ∈ c.edges, (age m a, age m b) ∈ s.edges
  linear : ∀ a c, readCell heap a = some c → c.linear = true → age m a ∈ s.linear

def checkCut (s : Summary) : Bool :=
  decide (Age.young ∉ s.roots ∧ (Age.retained, Age.young) ∉ s.edges ∧ Age.young ∉ s.linear)

theorem age_retained (m : Watermark) (a : Address) :
    age m a = .retained ↔ Retained m a := by
  unfold age Retained
  split <;> simp_all <;> omega

/-- A successful finite check suffices for *every* concrete graph the
analysis covers. Coverage is the obligation of the analysis producer. -/
theorem checkCut_sound {s : Summary} {m : Watermark} {ctx : Context} {heap : Heap}
    (covers : Covers s m ctx heap) (accepted : checkCut s = true) : CanRewind ctx heap m := by
  obtain ⟨roots, edges, linear⟩ := of_decide_eq_true accepted
  constructor
  · intro a h
    apply (age_retained m a).mp
    have fact := covers.roots a h
    cases e : age m a with
    | retained => rfl
    | young => exact False.elim (roots (e ▸ fact))
  · intro a c old read b h
    apply (age_retained m b).mp
    have fact := covers.edges a c read b h
    rw [(age_retained m a).mpr old] at fact
    cases e : age m b with
    | retained => rfl
    | young => exact False.elim (edges (e ▸ fact))
  · intro a c read lin
    apply (age_retained m a).mp
    have fact := covers.linear a c read lin
    cases e : age m a with
    | retained => rfl
    | young => exact False.elim (linear (e ▸ fact))

example : checkCut ⟨[.retained], [(.retained, .retained), (.young, .young)], []⟩ = true := by decide
example : checkCut ⟨[], [(.retained, .young)], []⟩ = false := by decide
example : checkCut ⟨[.young], [], []⟩ = false := by decide
example : checkCut ⟨[], [], [.young]⟩ = false := by decide

theorem retained_read {heap : Heap} {m : Watermark} {a : Address}
    (h : Retained m a) : readCell (rewind heap m) a = readCell heap a := by
  by_cases r : a.region = m.region
  · simp [readCell, rewind, r, h r]
  · simp [readCell, rewind, r]

/-- Every reachable access, including through a cycle or an output
parameter, still resolves to the identical cell after rewind (E0796). -/
theorem rewind_safety {ctx : Context} {heap : Heap} {m : Watermark} {a : Address}
    (ok : CanRewind ctx heap m) (live : Reachable ctx heap a) :
    Retained m a ∧ Reachable ctx (rewind heap m) a ∧
      readCell (rewind heap m) a = readCell heap a := by
  induction live with
  | root h =>
    have keep := ok.roots _ h
    exact ⟨keep, .root h, retained_read keep⟩
  | edge _ read member ih =>
    have keep := ok.stores _ _ ih.1 read _ member
    exact ⟨keep, .edge ih.2.1 (ih.2.2.trans read) member, retained_read keep⟩

/-- A live linear payload cannot be discarded even if it has no root. -/
theorem rewind_preserves_linear {ctx : Context} {heap : Heap} {m : Watermark}
    {a : Address} {c : Cell} (ok : CanRewind ctx heap m)
    (read : readCell heap a = some c) (lin : c.linear = true) :
    readCell (rewind heap m) a = some c :=
  (retained_read (ok.obligations a c read lin)).trans read

theorem young_root_rejected {ctx : Context} {heap : Heap} {m : Watermark}
    {a : Address} (root : a ∈ ctx.roots) (r : a.region = m.region) (young : m.floor ≤ a.slot) :
    ¬ CanRewind ctx heap m := fun ok => Nat.not_lt_of_ge young (ok.roots a root r)

def writeCell (heap : Heap) (a : Address) (value : Option Cell) : Heap :=
  fun r => if r = a.region then (heap r).set a.slot value else heap r

theorem take_consumes (heap : Heap) (a : Address) :
    readCell (writeCell heap a none) a = none := by
  by_cases h : a.slot < (heap a.region).length
  · simp [readCell, writeCell, h]
  · simp [readCell, writeCell, h]

theorem set_cannot_retain_young {ctx : Context} {heap : Heap} {m : Watermark}
    {a b : Address} {c : Cell} (old : Retained m a) (valid : a.slot < (heap a.region).length)
    (stored : b ∈ c.edges) (young : ¬ Retained m b) :
    ¬ CanRewind ctx (writeCell heap a (some c)) m := by
  intro ok
  have read : readCell (writeCell heap a (some c)) a = some c := by
    simp [readCell, writeCell, valid]
  exact young (ok.stores a c old read b stored)

/-- Instantiating distinct formal labels by distinct actual labels
preserves and reflects the watermark ordering, including other regions. -/
theorem rename_preserves_cut (ρ : Nat → Nat) (inj : ∀ x y, ρ x = ρ y → x = y)
    (m : Watermark) (a : Address) :
    Retained { m with region := ρ m.region } { a with region := ρ a.region } ↔ Retained m a :=
  ⟨fun h e => h (congrArg ρ e), fun h e => h (inj _ _ e)⟩

/-! Producing the cut summary.

    The compiler's cut pass only needs the names read after the cut.
    A source variable aliases its pre-binding origin. A branded expression
    with no known origin can yield any address. Tuples, closures and control
    joins combine origins. This is a may analysis, so an untaken branch can
    cause rejection. Name indices here are binding identities.
-/

abbrev Values := Nat → List Address
abbrev Young := Nat → Bool

inductive Origin where
  | plain
  | alias (name : Nat)
  | branded
  | pair (left right : Origin)
  | branch (left right : Origin)
  | capture (values : Origin)

def Origin.may (y : Young) : Origin → Bool
  | .plain => false
  | .alias n => y n
  | .branded => true
  | .pair l r | .branch l r => l.may y || r.may y
  | .capture c => c.may y

inductive Produces (env : Values) : Origin → List Address → Prop where
  | plain : Produces env .plain []
  | alias (n) : Produces env (.alias n) (env n)
  | branded (xs) : Produces env .branded xs
  | pair : Produces env l xs → Produces env r ys →
      Produces env (.pair l r) (xs ++ ys)
  | left : Produces env l xs → Produces env (.branch l r) xs
  | right : Produces env r xs → Produces env (.branch l r) xs
  | capture : Produces env e xs → Produces env (.capture e) xs

def Tracks (m : Watermark) (env : Values) (y : Young) : Prop :=
  ∀ n, y n = false → ∀ a ∈ env n, Retained m a

theorem origin_sound {m : Watermark} {env : Values} {y : Young}
    {e : Origin} {xs : List Address} (tracks : Tracks m env y) (run : Produces env e xs)
    (clear : e.may y = false) : ∀ a ∈ xs, Retained m a := by
  induction run with
  | plain => simp
  | alias n => exact tracks n clear
  | branded => simp [Origin.may] at clear
  | pair _ _ ih₁ ih₂ =>
    simp [Origin.may] at clear
    intro a ha
    exact (List.mem_append.mp ha).elim (ih₁ clear.1 a) (ih₂ clear.2 a)
  | left _ ih => simp [Origin.may] at clear; exact ih clear.1
  | right _ ih => simp [Origin.may] at clear; exact ih clear.2
  | capture _ ih => exact ih clear

-- A simultaneous batch reads only the preceding environment. Thus a name
-- shadowed by one tuple component still denotes its old value in another.
abbrev Bindings := List (Nat × Origin)

def install {α : Type} (env : Nat → α) (name : Nat) (value : α) : Nat → α :=
  fun n => if n = name then value else env n

-- Remove all shadowed names, then union every possible young component.
-- This also covers repeated names regardless of the order of destructuring.
def bindCut (y : Young) (bs : Bindings) : Young := fun k =>
  (y k && !(bs.any fun b => b.1 == k)) ||
    bs.any fun b => b.1 == k && b.2.may y

theorem bindCut_perm {bs cs : Bindings} (p : bs.Perm cs) (y : Young) :
    bindCut y bs = bindCut y cs := by
  funext k
  simp only [bindCut, List.any_eq, p.mem_iff]

inductive BindRun (env : Values) : Bindings → Values → Prop where
  | nil : BindRun env [] env
  | cons : Produces env e xs → BindRun env rest out →
      BindRun env ((n, e) :: rest) (install out n xs)

theorem bindCut_sound {m : Watermark} {env out : Values} {y : Young} {bs : Bindings}
    (tracks : Tracks m env y) (run : BindRun env bs out) : Tracks m out (bindCut y bs) := by
  induction run with
  | nil => simpa [bindCut, Tracks] using tracks
  | @cons e xs rest out n ev _ ih =>
    intro k
    by_cases h : n = k
    · subst k
      intro clear
      have cold : e.may y = false := by
        cases h : e.may y with
        | false => rfl
        | true => simp [bindCut, h] at clear
      simpa [install] using origin_sound (m := m) tracks ev cold
    · simpa [bindCut, install, h, Ne.symm h] using ih k

-- The Stage 2 table stores all marks together and shadows rows in place.
-- A single name may be young at an outer mark and old at an inner one.
structure AllocationRow where
  mark : Nat
  name : Nat
  live : Bool

abbrev Table := List AllocationRow

def isYoung (rows : Table) (mark : Nat) : Young := fun name =>
  rows.any fun r => r.live && r.mark == mark && r.name == name

-- Each right hand side is classified relative to the brand of its mark.
abbrev PatternRows := List (Nat × (Nat → Origin))

def projectRows (bs : PatternRows) (mark : Nat) : Bindings :=
  bs.map fun (n, e) => (n, e mark)

def shadowRows (rows : Table) (bs : PatternRows) : Table :=
  rows.map fun r => { r with live := r.live && !(bs.any fun b => b.1 == r.name) }

def pendingRows (rows : Table) (bs : PatternRows) (mark : Nat) : Table :=
  bs.filterMap fun (n, e) =>
    if (e mark).may (isYoung rows mark) then some ⟨mark, n, true⟩ else none

def bindRows (rows : Table) (marks : List Nat) (bs : PatternRows) : Table :=
  shadowRows rows bs ++ marks.flatMap (pendingRows rows bs)

theorem shadow_rows_eq (rows : Table) (bs : PatternRows) (m k : Nat) :
    isYoung (shadowRows rows bs) m k =
      (isYoung rows m k && !(bs.any fun b => b.1 == k)) := by
  induction rows with
  | nil => simp [shadowRows, isYoung]
  | cons r rows ih =>
    simp only [shadowRows, isYoung, List.map_cons, List.any_cons] at ih ⊢
    rw [ih]
    by_cases e : r.name = k
    · cases h : (bs.any fun b => b.1 == k) <;> simp [e, h]
    · have no : (r.name == k) = false := by simp [e]
      simp [no]

theorem pending_rows_eq (rows : Table) (bs : PatternRows) (i m k : Nat) :
    isYoung (pendingRows rows bs i) m k =
      (i == m && (projectRows bs m).any fun b => b.1 == k && b.2.may (isYoung rows m)) := by
  induction bs with
  | nil => simp [pendingRows, isYoung, projectRows]
  | cons b bs ih =>
    obtain ⟨n, e⟩ := b
    by_cases id : i = m
    · subst i
      cases h : (e m).may (isYoung rows m) <;>
        simp [pendingRows, projectRows, h, isYoung] at ih ⊢ <;> simp_all
    · have no : (i == m) = false := by simp [id]
      cases h : (e i).may (isYoung rows i) <;>
        simp [pendingRows, h, no, isYoung] at ih ⊢ <;> simp_all

theorem bind_rows_eq (rows : Table) (marks : List Nat) (bs : PatternRows)
    {m : Nat} (active : m ∈ marks) :
    isYoung (bindRows rows marks bs) m = bindCut (isYoung rows m) (projectRows bs m) := by
  funext k
  have app (xs ys : Table) :
      isYoung (xs ++ ys) m k = (isYoung xs m k || isYoung ys m k) := by
    simp only [isYoung, List.any_append]
  have pending : isYoung (marks.flatMap (pendingRows rows bs)) m k =
      ((projectRows bs m).any fun b => b.1 == k && b.2.may (isYoung rows m)) := by
    change (marks.flatMap _).any _ = _
    rw [List.any_flatMap]
    change (marks.any fun i => isYoung (pendingRows rows bs i) m k) = _
    simp only [pending_rows_eq]
    apply Bool.eq_iff_iff.mpr
    simp only [List.any_eq_true, Bool.and_eq_true, beq_iff_eq]
    exact ⟨fun ⟨_, _, _, h⟩ => h, fun h => ⟨m, active, rfl, h⟩⟩
  rw [bindRows, app, shadow_rows_eq, pending]
  simp [bindCut, projectRows, Function.comp_def]

theorem bind_rows_sound {m : Watermark} {env out : Values} {rows : Table}
    {marks : List Nat} {bs : PatternRows} {i : Nat} (active : i ∈ marks)
    (tracks : Tracks m env (isYoung rows i)) (run : BindRun env (projectRows bs i) out) :
    Tracks m out (isYoung (bindRows rows marks bs) i) := by
  rw [bind_rows_eq rows marks bs active]
  exact bindCut_sound tracks run

def scanCut (y : Young) : List Bindings → Young
  | [] => y
  | bs :: rest => scanCut (bindCut y bs) rest

inductive ScanRun : Values → List Bindings → Values → Prop where
  | nil : ScanRun env [] env
  | cons : BindRun env bs mid → ScanRun mid rest out → ScanRun env (bs :: rest) out

theorem scanCut_sound {m : Watermark} {env out : Values} {y : Young} {bs : List Bindings}
    (tracks : Tracks m env y) (run : ScanRun env bs out) : Tracks m out (scanCut y bs) := by
  induction run generalizing y with
  | nil => exact tracks
  | cons h _ ih => exact ih (bindCut_sound tracks h)

/-! Heap effects traversed by the write check. A replacement and a
collection extension both add the payload's edges. A nested rewind can
only remove cells. A linear allocation scopes the matching consuming take
around its body, including all iterations of an inner loop. -/

inductive Mutation where
  | skip
  | publish (value : Origin)
  | allocate
  | consume
  | owning (body : Mutation)
  | nestedRewind
  | seq (first second : Mutation)
  | branch (left right : Mutation)
  | loop (body : Mutation)

def Mutation.mayWrite : Mutation → Bool
  | .skip | .allocate | .consume | .nestedRewind => false
  | .publish value => value.may (fun _ => true)
  | .owning body | .loop body => body.mayWrite
  | .seq p q | .branch p q => p.mayWrite || q.mayWrite

def appendCell (h : Heap) (r : Nat) (c : Cell) : Heap :=
  fun n => if n = r then h n ++ [some c] else h n

def tip (h : Heap) (m : Watermark) : Address := ⟨m.region, (h m.region).length⟩

def publish (h : Heap) (a : Address) (c : Cell) (grow : Bool) (xs : List Address) : Heap :=
  writeCell h a (some { c with edges := (if grow then c.edges else []) ++ xs })

-- The scan is relative to one region. An unbranded value may still
-- contain pointers into *other* heaps. Keep these edges in the graph.
inductive Published (m : Watermark) : Origin → List Address → Prop where
  | known : Produces env e xs → Published m e xs
  | other : (∀ a ∈ xs, a.region ≠ m.region) → Published m .plain xs

theorem published_cold {m : Watermark} {e : Origin} {xs : List Address}
    (ev : Published m e xs) (clear : e.may (fun _ => true) = false) :
    ∀ a ∈ xs, Retained m a := by
  cases ev with
  | known run => exact origin_sound (y := fun _ => true) (by simp [Tracks]) run clear
  | other diff => exact fun a mem eq => False.elim (diff a mem eq)

inductive Executes (m : Watermark) : Mutation → Heap → Heap → Prop where
  | skip : Executes m .skip h h
  | noWrite : Executes m (.publish e) h h
  | publish : readCell h a = some c → Published m e xs →
      Executes m (.publish e) h (publish h a c grow xs)
  | allocate : m.floor ≤ (h m.region).length →
      Executes m .allocate h (appendCell h m.region ⟨xs, false⟩)
  | consume : Executes m .consume h (writeCell h a none)
  | owning : m.floor ≤ (h m.region).length →
      Executes m p (appendCell h m.region ⟨xs, true⟩) out →
      Executes m (.owning p) h (writeCell out (tip h m) none)
  | nestedRewind : Executes m .nestedRewind h (rewind h inner)
  | seq : Executes m p h mid → Executes m q mid out → Executes m (.seq p q) h out
  | left : Executes m p h out → Executes m (.branch p q) h out
  | right : Executes m q h out → Executes m (.branch p q) h out
  | stop : Executes m (.loop p) h h
  | iterate : Executes m p h mid → Executes m (.loop p) mid out → Executes m (.loop p) h out

def OldEdges (m : Watermark) (h : Heap) : Prop :=
  ∀ a c, Retained m a → readCell h a = some c → ∀ b ∈ c.edges, Retained m b

def Owes (h : Heap) (a : Address) : Prop :=
  ∃ c, readCell h a = some c ∧ c.linear = true

theorem read_write_other {a b : Address} (h : Heap) (v : Option Cell) (ne : a ≠ b) :
    readCell (writeCell h a v) b = readCell h b := by
  by_cases r : b.region = a.region
  · have s : a.slot ≠ b.slot := fun e => ne (by cases a; cases b; simp_all)
    simp [readCell, writeCell, r, s]
  · simp [readCell, writeCell, r]

theorem read_append_other {a : Address} {h : Heap} {m : Watermark} (c : Cell)
    (ne : a ≠ tip h m) : readCell (appendCell h m.region c) a = readCell h a := by
  by_cases r : a.region = m.region
  · have s : a.slot ≠ (h m.region).length := fun e => ne (by cases a; simp_all [tip])
    by_cases lt : a.slot < (h m.region).length
    · simp [readCell, appendCell, r, List.getElem?_append_left lt]
    · have gt : (h m.region).length + 1 ≤ a.slot := by omega
      simp [readCell, appendCell, r, List.getElem?_eq_none (by simpa using gt :
        (h m.region ++ [some c]).length ≤ a.slot), List.getElem?_eq_none (by omega :
        (h m.region).length ≤ a.slot)]
  · simp [readCell, appendCell, r]

theorem read_rewind_inv {a : Address} {h : Heap} {m : Watermark} {c : Cell}
    (read : readCell (rewind h m) a = some c) : readCell h a = some c := by
  by_cases keep : Retained m a
  · rwa [retained_read keep] at read
  · simp [Retained] at keep
    obtain ⟨eq, le⟩ := keep
    simp [readCell, rewind, eq, List.getElem?_take, Nat.not_lt.mpr le] at read

theorem read_publish {h : Heap} {a : Address} {c : Cell} {grow : Bool} {xs : List Address}
    (read : readCell h a = some c) :
    readCell (publish h a c grow xs) a =
      some { c with edges := (if grow then c.edges else []) ++ xs } := by
  by_cases v : a.slot < (h a.region).length
  · simp [publish, readCell, writeCell, v]
  · simp [readCell, List.getElem?_eq_none (Nat.le_of_not_lt v)] at read

theorem no_new_obligations {m : Watermark} {p : Mutation} {h out : Heap}
    (run : Executes m p h out) (a : Address) : Owes out a → Owes h a := by
  induction run with
  | skip | stop | noWrite => exact id
  | left _ ih | right _ ih => exact ih
  | seq _ _ ih₁ ih₂ | iterate _ _ ih₁ ih₂ => exact fun o => ih₁ (ih₂ o)
  | nestedRewind =>
    rintro ⟨c, read, lin⟩
    exact ⟨c, read_rewind_inv read, lin⟩
  | @consume h b =>
    by_cases e : b = a
    · simp [e, Owes, take_consumes]
    · simp [Owes, read_write_other _ _ e]
  | @publish h b c e xs grow read _ =>
    by_cases eq : b = a
    · subst b
      rintro ⟨d, r, lin⟩
      rw [read_publish read] at r
      cases r
      exact ⟨c, read, lin⟩
    · simp [Owes, publish, read_write_other _ _ eq]
  | @allocate h xs _ =>
    by_cases eq : a = tip h m
    · simp [eq, Owes, tip, readCell, appendCell]
    · simp [Owes, read_append_other _ eq]
  | @owning h p xs out _ _ ih =>
    by_cases eq : a = tip h m
    · simp [eq, Owes, take_consumes]
    · intro o
      rw [show Owes (writeCell out (tip h m) none) a = Owes out a by
        simp [Owes, read_write_other _ _ (Ne.symm eq)]] at o
      simpa [Owes, read_append_other _ eq] using ih o

theorem consume_preserves_edges {h : Heap} {m : Watermark} (a : Address) (old : OldEdges m h) :
    OldEdges m (writeCell h a none) := by
  intro b c keep read
  by_cases e : a = b
  · simp [e, take_consumes] at read
  · rw [read_write_other _ _ e] at read
    exact old b c keep read

theorem append_preserves_edges {h : Heap} {m : Watermark} (c : Cell) (old : OldEdges m h)
    (floor : m.floor ≤ (h m.region).length) : OldEdges m (appendCell h m.region c) := by
  intro a d keep read
  have ne : a ≠ tip h m := by
    rintro rfl
    exact Nat.not_lt.mpr floor (keep rfl)
  rw [read_append_other _ ne] at read
  exact old a d keep read

theorem write_scan_sound {m : Watermark} {p : Mutation} {h out : Heap}
    (run : Executes m p h out) (ok : p.mayWrite = false) (old : OldEdges m h) :
    OldEdges m out := by
  induction run with
  | skip | stop | noWrite => exact old
  | left _ ih => simp [Mutation.mayWrite] at ok; exact ih ok.1 old
  | right _ ih => simp [Mutation.mayWrite] at ok; exact ih ok.2 old
  | seq _ _ ih₁ ih₂ =>
    simp [Mutation.mayWrite] at ok
    exact ih₂ ok.2 (ih₁ ok.1 old)
  | iterate _ _ ih₁ ih₂ => exact ih₂ ok (ih₁ ok old)
  | nestedRewind => exact fun a c keep read => old a c keep (read_rewind_inv read)
  | consume => exact consume_preserves_edges _ old
  | allocate floor => exact append_preserves_edges _ old floor
  | owning floor _ ih => exact consume_preserves_edges _ (ih ok (append_preserves_edges _ old floor))
  | @publish h b c e xs grow read ev =>
    intro a d keep atCell
    by_cases eq : b = a
    · subst b
      rw [read_publish read] at atCell
      cases atCell
      intro v member
      rcases List.mem_append.mp member with prev | new
      · cases grow with
        | false => simp at prev
        | true => exact old a c keep read v prev
      · exact published_cold ev ok v new
    · unfold publish at atCell
      rw [read_write_other _ _ eq] at atCell
      exact old a d keep atCell

-- At acquisition the watermark is the current length. Every reference
-- already in a root or a cell is within its region's current bounds.
structure AtCheckpoint (m : Watermark) (env : Values) (h : Heap) : Prop where
  floor : m.floor = (h m.region).length
  locals : ∀ n a, a ∈ env n → a.slot < (h a.region).length
  edges : ∀ a c, readCell h a = some c → ∀ b ∈ c.edges, b.slot < (h b.region).length

theorem before_floor {m : Watermark} {env : Values} {h : Heap}
    (start : AtCheckpoint m env h) {a : Address} (bound : a.slot < (h a.region).length) :
    Retained m a := by
  intro eq
  rwa [eq, ← start.floor] at bound

structure CutPlan where
  lets : List Bindings
  result : Origin
  locals : Origin
  outputs : Origin
  handlers : Origin
  effects : Mutation

def CutPlan.roots (plan : CutPlan) : Origin :=
  .pair (.pair (.pair plan.result plan.locals) plan.outputs) plan.handlers

-- A possible old-to-young publication is sufficient to reject. All other
-- edge directions are included even when unreachable.
def compileCut (plan : CutPlan) : Summary :=
  let y := scanCut (fun _ => false) plan.lets
  let roots := if plan.roots.may y then [Age.retained, .young] else [.retained]
  let edges : List (Age × Age) := [(.retained, .retained), (.young, .retained), (.young, .young)]
  ⟨roots, if plan.effects.mayWrite then (.retained, .young) :: edges else edges, [.retained]⟩

structure CutRun (m : Watermark) (plan : CutPlan) (env : Values) (before : Heap)
    (out : Values) (ctx : Context) (after : Heap) : Prop where
  bindings : ScanRun env plan.lets out
  result : Produces out plan.result ctx.result
  locals : Produces out plan.locals ctx.locals
  outputs : Produces out plan.outputs ctx.outputs
  handlers : Produces out plan.handlers ctx.handlers
  effects : Executes m plan.effects before after

-- The linear scan is independent of the root and edge scans. A positive
-- finding adds young obligations without changing either of their results.
def Summary.withOwners (s : Summary) (reported : Bool) : Summary :=
  { s with linear := if reported then .young :: s.linear else s.linear }

theorem withOwners_check (s : Summary) (reported : Bool) :
    checkCut (s.withOwners reported) = (checkCut s && !reported) := by
  cases reported <;> simp [checkCut, Summary.withOwners]

theorem cover_with_owners {reported : Bool} {m : Watermark} {plan : CutPlan} {env : Values}
    {h after : Heap} {ctx : Context} (start : AtCheckpoint m env h)
    (edges : plan.effects.mayWrite = false → OldEdges m h → OldEdges m after)
    (linearLive : reported = false → ∀ a, Owes after a → Owes h a)
    (cold : plan.roots.may (scanCut (fun _ => false) plan.lets) = false →
      ∀ a ∈ ctx.roots, Retained m a) : Covers ((compileCut plan).withOwners reported) m ctx after := by
  constructor
  · intro a member
    cases ok : plan.roots.may (scanCut (fun _ => false) plan.lets) with
    | true => cases age m a <;> simp [Summary.withOwners, compileCut, ok]
    | false => simp [Summary.withOwners, compileCut, ok, (age_retained m a).mpr (cold ok a member)]
  · intro a c read b member
    have old : OldEdges m h :=
      fun v d _ r w e => before_floor start (start.edges v d r w e)
    by_cases write : plan.effects.mayWrite = true
    · cases age m a <;> cases age m b <;> simp [Summary.withOwners, compileCut, write]
    · have clear := Bool.eq_false_iff.mpr write
      cases ea : age m a with
      | young => cases age m b <;> simp [Summary.withOwners, compileCut, clear]
      | retained =>
        have keep := edges clear old a c
          ((age_retained m a).mp ea) read b member
        simp [Summary.withOwners, compileCut, clear, (age_retained m b).mpr keep]
  · intro a c read linear
    by_cases report : reported = true
    · cases age m a <;> simp [Summary.withOwners, compileCut, report]
    obtain ⟨d, prev, _⟩ := linearLive (Bool.eq_false_iff.mpr report) a ⟨c, read, linear⟩
    have bound : a.slot < (h a.region).length := by
      by_cases lt : a.slot < (h a.region).length
      · exact lt
      · simp [readCell, List.getElem?_eq_none (Nat.le_of_not_lt lt)] at prev
    simp [Summary.withOwners, compileCut, report, (age_retained m a).mpr (before_floor start bound)]

theorem cover_from_parts {m : Watermark} {plan : CutPlan} {env : Values}
    {h after : Heap} {ctx : Context} (start : AtCheckpoint m env h)
    (edges : plan.effects.mayWrite = false → OldEdges m h → OldEdges m after)
    (linearLive : ∀ a, Owes after a → Owes h a)
    (cold : plan.roots.may (scanCut (fun _ => false) plan.lets) = false →
      ∀ a ∈ ctx.roots, Retained m a) : Covers (compileCut plan) m ctx after := by
  exact cover_with_owners (reported := false) start edges (fun _ => linearLive) cold

theorem cover_from_roots {m : Watermark} {plan : CutPlan} {env : Values}
    {h after : Heap} {ctx : Context} (start : AtCheckpoint m env h)
    (effects : Executes m plan.effects h after)
    (cold : plan.roots.may (scanCut (fun _ => false) plan.lets) = false →
      ∀ a ∈ ctx.roots, Retained m a) : Covers (compileCut plan) m ctx after := by
  exact cover_from_parts start (write_scan_sound effects) (no_new_obligations effects) cold

/-- Coverage is derived from the pre-checkpoint bounds and execution,
including the unobserved arm of a join and a loop of arbitrary length.
There is no hypothesis about the final graph's coverage. -/
theorem compileCut_covers {m : Watermark} {plan : CutPlan} {env out : Values}
    {h after : Heap} {ctx : Context} (start : AtCheckpoint m env h)
    (run : CutRun m plan env h out ctx after) :
    Covers (compileCut plan) m ctx after := by
  apply cover_from_roots start run.effects
  have tracks : Tracks m env (fun _ => false) :=
    fun n _ b hb => before_floor start (start.locals n b hb)
  have roots : Produces out plan.roots ctx.roots :=
    .pair (.pair (.pair run.result run.locals) run.outputs) run.handlers
  exact origin_sound (scanCut_sound tracks run.bindings) roots

/-- Every path through the graph after a successful scan, with no depth
limit even if it revisits the same handle, reads exactly the old contents. -/
theorem checked_rewind {m : Watermark} {plan : CutPlan} {env out : Values}
    {h after : Heap} {ctx : Context} {a : Address} (start : AtCheckpoint m env h)
    (run : CutRun m plan env h out ctx after) (ok : checkCut (compileCut plan) = true)
    (live : Reachable ctx after a) :
    Retained m a ∧ Reachable ctx (rewind after m) a ∧
      readCell (rewind after m) a = readCell after a :=
  rewind_safety (checkCut_sound (compileCut_covers start run) ok) live

/-! A lexical block starts immediately after acquisition and ends at the
direct rewind. The terminal expressions describe the demanded bindings in
the continuation, including values read by closures and handlers. We keep
the branch taken at runtime independent of the branch scanned statically. -/

-- The source checker copies the age of an exact alias. For other
-- expressions it only knows whether the type can carry this brand.
def Origin.classify (e : Origin) : Origin :=
  match e with
  | .alias n => .alias n
  | _ => if e.may (fun _ => true) then .branded else .plain

theorem plain_empty {env : Values} {e : Origin} {xs : List Address}
    (ev : Produces env e xs) (no : e.may (fun _ => true) = false) : xs = [] := by
  induction ev with
  | plain => rfl
  | alias | branded => simp [Origin.may] at no
  | pair _ _ hl hr =>
    simp [Origin.may] at no
    simp [hl no.1, hr no.2]
  | left _ ih => simp [Origin.may] at no; exact ih no.1
  | right _ ih => simp [Origin.may] at no; exact ih no.2
  | capture _ ih => exact ih no

theorem classify_sound {env : Values} {e : Origin} {xs : List Address}
    (ev : Produces env e xs) : Produces env e.classify xs := by
  unfold Origin.classify
  split
  · exact ev
  · split
    · exact .branded _
    · rename_i no
      rw [plain_empty ev (Bool.eq_false_iff.mpr no)]
      exact .plain

def classifyBindings (bs : Bindings) : Bindings :=
  bs.map fun (n, e) => (n, e.classify)

theorem classify_bindings_sound {env out : Values} {bs : Bindings}
    (ev : BindRun env bs out) : BindRun env (classifyBindings bs) out := by
  induction ev with
  | nil => exact .nil
  | cons ev _ ih => exact .cons (classify_sound ev) ih

inductive CutBlock where
  | rewind (result locals outputs handlers : Origin)
  | stmt (writes : Mutation) (bindings : Bindings) (rest : CutBlock)

-- One pass in source order. The write visitor sees the statement before
-- its names enter scope. The final check is the union of post-cut uses.
def CutBlock.accepts (y : Young) : CutBlock → Bool
  | .rewind r l o h => !(r.may y || l.may y || o.may y || h.may y)
  | .stmt w bs tail => !w.mayWrite && tail.accepts (bindCut y (classifyBindings bs))

def CutBlock.plan : CutBlock → CutPlan
  | .rewind r l o h => ⟨[], r, l, o, h, .skip⟩
  | .stmt w bs tail =>
    let p := tail.plan
    { p with lets := classifyBindings bs :: p.lets, effects := .seq w p.effects }

inductive RunBlock (m : Watermark) : CutBlock → Values → Heap → Values → Context → Heap → Prop where
  | rewind : Produces env r ctx.result → Produces env l ctx.locals →
      Produces env o ctx.outputs → Produces env h ctx.handlers →
      RunBlock m (.rewind r l o h) env heap env ctx heap
  | stmt : Executes m w heap mid → BindRun env bs env' →
      RunBlock m tail env' mid out ctx after →
      RunBlock m (.stmt w bs tail) env heap out ctx after

theorem plan_sound {m : Watermark} {block : CutBlock} {env out : Values}
    {h after : Heap} {ctx : Context} (run : RunBlock m block env h out ctx after) :
    CutRun m block.plan env h out ctx after := by
  induction run with
  | rewind r l o h => exact ⟨.nil, r, l, o, h, .skip⟩
  | stmt effect bind _ ih =>
    exact ⟨.cons (classify_bindings_sound bind) ih.bindings, ih.result, ih.locals,
           ih.outputs, ih.handlers, .seq effect ih.effects⟩

theorem accepts_scan (block : CutBlock) (y : Young) :
    block.accepts y = true ↔ block.plan.effects.mayWrite = false ∧
      block.plan.roots.may (scanCut y block.plan.lets) = false := by
  induction block generalizing y with
  | rewind => simp [CutBlock.accepts, CutBlock.plan, CutPlan.roots, Origin.may,
                    Mutation.mayWrite, scanCut]
  | stmt w bs tail ih =>
    simp [CutBlock.accepts, ih, CutBlock.plan, CutPlan.roots, Mutation.mayWrite,
          scanCut, and_assoc]

theorem accepts_iff_checkCut (block : CutBlock) :
    block.accepts (fun _ => false) = true ↔ checkCut (compileCut block.plan) = true := by
  rw [accepts_scan]
  cases a : block.plan.effects.mayWrite <;>
    cases b : block.plan.roots.may (scanCut (fun _ => false) block.plan.lets) <;>
    simp [checkCut, compileCut, a, b]

-- With two ages any reachable age has a simple path of length at most
-- one from some root age. Concrete paths can have arbitrary length.
def Summary.contains (s : Summary) (a : Age) : Prop :=
  a ∈ s.roots ∨ ∃ b ∈ s.roots, (b, a) ∈ s.edges

theorem summary_reaches {m : Watermark} {s : Summary} {h : Heap}
    {ctx : Context} {a : Address} (cover : Covers s m ctx h) (live : Reachable ctx h a) :
    s.contains (age m a) := by
  induction live with
  | root hr => exact .inl (cover.roots _ hr)
  | @edge u v c _ read hb ih =>
    have step := cover.edges u c read v hb
    rcases ih with root | ⟨r, root, prev⟩
    · exact .inr ⟨_, root, step⟩
    · have cases' : age m v = r ∨ age m v = age m u ∨ age m u = r := by
        cases r <;> cases age m u <;> cases age m v <;> simp
      rcases cases' with eq | eq | eq
      · exact .inl (eq.symm ▸ root)
      · rw [eq]
        exact .inr ⟨_, root, prev⟩
      · rw [eq] at step
        exact .inr ⟨_, root, step⟩

theorem reachable_covered {m : Watermark} {block : CutBlock} {env out : Values}
    {h after : Heap} {ctx : Context} {a : Address} (start : AtCheckpoint m env h)
    (run : RunBlock m block env h out ctx after) (live : Reachable ctx after a) :
    (compileCut block.plan).contains (age m a) :=
  summary_reaches (compileCut_covers start (plan_sound run)) live

theorem accepted_block_safe {m : Watermark} {block : CutBlock} {env out : Values}
    {h after : Heap} {ctx : Context} (start : AtCheckpoint m env h)
    (run : RunBlock m block env h out ctx after)
    (ok : block.accepts (fun _ => false) = true) :
    (∀ a, Reachable ctx after a → Retained m a ∧ Reachable ctx (rewind after m) a ∧
        readCell (rewind after m) a = readCell after a) ∧
    (∀ a c, readCell after a = some c → c.linear = true →
        readCell (rewind after m) a = some c) := by
  have check := (accepts_iff_checkCut block).mp ok
  have safe := checkCut_sound (compileCut_covers start (plan_sound run)) check
  exact ⟨fun _ live => rewind_safety safe live,
         fun _ _ read lin => (retained_read (safe.obligations _ _ read lin)).trans read⟩

/-! The continuation after a direct rewind. The free-name visitor in
vesper-core and the Stage 2 report/shadow loop have different traversal
orders. In a block the initializer is visited before its pattern shadows
the rest. A closure scopes its parameters over its body. A match arm,
for body or handler clause scopes its own pattern, leaving the scrutinee,
iterator and state initializer outside. These operations suffice to
describe the external reads of those expressions. -/

inductive Uses where
  | empty
  | name (n : Nat)
  | both (first second : Uses)
  | scope (names : List Nat) (body : Uses)
  | choice (left right : Uses)
  | loop (body : Uses)

def Uses.free : Uses → List Nat
  | .empty => []
  | .name n => [n]
  | .both p q | .choice p q => p.free ++ q.free
  | .scope ns p => p.free.filter (fun n => n ∉ ns)
  | .loop p => p.free

-- Query first and erase shadowed names only on entry to their scope.
def Uses.report (dead : Young) : Uses → Bool
  | .empty => false
  | .name n => dead n
  | .both p q | .choice p q => p.report dead || q.report dead
  | .scope ns p => p.report (fun n => if n ∈ ns then false else dead n)
  | .loop p => p.report dead

theorem report_iff_free (u : Uses) (dead : Young) :
    u.report dead = false ↔ ∀ n ∈ u.free, dead n = false := by
  induction u generalizing dead with
  | empty | name => simp [Uses.free, Uses.report]
  | both _ _ ih₁ ih₂ | choice _ _ ih₁ ih₂ =>
    simp [Uses.free, Uses.report, ih₁, ih₂, or_imp, forall_and]
  | loop _ ih => exact ih _
  | scope ns p ih =>
    rw [Uses.report, ih, Uses.free]
    simp only [List.mem_filter, decide_eq_true_eq]
    constructor
    · intro clear n hn
      simpa [hn.2] using clear n hn.1
    · intro clear n hn
      split
      · rfl
      · next h => exact clear n ⟨hn, h⟩

-- Only handles read from the environment present at the cut count as
-- external reads. A later binding may read one in its initializer. The
-- initializer contributes those reads in the preceding 'both' node.
inductive Reads : Values → Uses → List Address → Prop where
  | empty : Reads env .empty []
  | name : Reads env (.name n) (env n)
  -- A projection or a partial capture may read only some components.
  | project : Reads env u xs → ys ⊆ xs → Reads env u ys
  | both : Reads env p xs → Reads env q ys → Reads env (.both p q) (xs ++ ys)
  | scope : Reads (fun n => if n ∈ ns then [] else env n) p xs →
      Reads env (.scope ns p) xs
  | left : Reads env p xs → Reads env (.choice p q) xs
  | right : Reads env q xs → Reads env (.choice p q) xs
  | stop : Reads env (.loop p) []
  | again : Reads env p xs → Reads env (.loop p) ys → Reads env (.loop p) (xs ++ ys)

theorem reads_covered {env : Values} {u : Uses} {xs : List Address} (ev : Reads env u xs) :
    ∀ a ∈ xs, a ∈ u.free.flatMap env := by
  induction ev with
  | empty | stop => simp
  | name => simp [Uses.free]
  | project _ sub ih => exact fun a ha => ih a (sub ha)
  | both _ _ ih₁ ih₂ =>
    intro a ha
    simp only [Uses.free, List.flatMap_append, List.mem_append]
    exact (List.mem_append.mp ha).imp (ih₁ a) (ih₂ a)
  | left _ ih => exact fun a ha => by simp [Uses.free, List.flatMap_append, ih a ha]
  | right _ ih => exact fun a ha => by simp [Uses.free, List.flatMap_append, ih a ha]
  | again _ _ ih₁ ih₂ =>
    exact fun a ha => (List.mem_append.mp ha).elim (ih₁ a) (ih₂ a)
  | @scope ns env p xs _ ih =>
    intro a ha
    obtain ⟨n, used, found⟩ := List.mem_flatMap.mp (ih a ha)
    by_cases localName : n ∈ ns
    · simp [localName] at found
    · exact List.mem_flatMap.mpr ⟨n, by simp [Uses.free, used, localName],
                                  by simpa [localName] using found⟩

def aliases : List Nat → Origin
  | [] => .plain
  | n :: ns => .pair (.alias n) (aliases ns)

theorem aliases_produce (env : Values) (ns : List Nat) :
    Produces env (aliases ns) (ns.flatMap env) := by
  induction ns with
  | nil => exact .plain
  | cons n _ ih => exact .pair (.alias n) ih

theorem aliases_report (u : Uses) (y : Young) : (aliases u.free).may y = u.report y := by
  have aux (ns : List Nat) : (aliases ns).may y = false ↔ ∀ n ∈ ns, y n = false := by
    induction ns with
    | nil => simp [aliases, Origin.may]
    | cons n ns ih => simp [aliases, Origin.may, ih]
  have h := (aux u.free).trans (report_iff_free u y).symm
  cases l : (aliases u.free).may y <;> cases r : u.report y <;> simp [l, r] at h ⊢

-- The terminal carries the continuation syntax, not a set of roots
-- supplied by a proof obligation. The read traces may take different
-- branches on each iteration.
inductive Flow where
  | rewind (result locals outputs handlers : Uses)
  | stmt (writes : Mutation) (bindings : Bindings) (rest : Flow)

def Flow.scan (y : Young) : Flow → Bool
  | .rewind r l o h => !(r.report y || l.report y || o.report y || h.report y)
  | .stmt w bs tail => !w.mayWrite && tail.scan (bindCut y (classifyBindings bs))

def Flow.block : Flow → CutBlock
  | .rewind r l o h =>
    .rewind (aliases r.free) (aliases l.free) (aliases o.free) (aliases h.free)
  | .stmt w bs tail => .stmt w bs tail.block

theorem flow_scan_eq (flow : Flow) (y : Young) :
    flow.scan y = flow.block.accepts y := by
  induction flow generalizing y with
  | rewind => simp [Flow.scan, Flow.block, CutBlock.accepts, aliases_report]
  | stmt _ _ _ ih => simp [Flow.scan, Flow.block, CutBlock.accepts, ih]

inductive RunFlow (m : Watermark) : Flow → Values → Heap → Context → Heap → Prop where
  | rewind {env : Values} {r l o h : Uses} {ctx : Context} {heap : Heap} :
      Reads env r ctx.result → Reads env l ctx.locals →
      Reads env o ctx.outputs → Reads env h ctx.handlers →
      RunFlow m (.rewind r l o h) env heap ctx heap
  | stmt : Executes m w heap mid → BindRun env bs env' →
      RunFlow m tail env' mid ctx after →
      RunFlow m (.stmt w bs tail) env heap ctx after

theorem run_flow_projects {m : Watermark} {flow : Flow} {env : Values}
    {h after : Heap} {ctx : Context} (run : RunFlow m flow env h ctx after) :
    ∃ out expanded, RunBlock m flow.block env h out expanded after ∧
      ∀ a ∈ ctx.roots, a ∈ expanded.roots := by
  induction run with
  | @rewind env r l o handlers ctx heap hr hl ho hh =>
    refine ⟨env, ⟨r.free.flatMap env, l.free.flatMap env, o.free.flatMap env,
                  handlers.free.flatMap env⟩, .rewind (aliases_produce env _) (aliases_produce env _)
                  (aliases_produce env _) (aliases_produce env _), ?_⟩
    intro a ha
    simp only [Context.roots, List.mem_append] at ha ⊢
    exact ha.imp (fun prev => prev.imp (fun first =>
      first.imp (reads_covered hr a) (reads_covered hl a)) (reads_covered ho a))
      (reads_covered hh a)
  | stmt effect binds _ ih =>
    obtain ⟨out, expanded, ev, sub⟩ := ih
    exact ⟨out, expanded, .stmt effect binds ev, sub⟩

theorem flow_covers {m : Watermark} {flow : Flow} {env : Values}
    {h after : Heap} {ctx : Context} (start : AtCheckpoint m env h)
    (run : RunFlow m flow env h ctx after) :
    Covers (compileCut flow.block.plan) m ctx after := by
  obtain ⟨_, _, ev, sub⟩ := run_flow_projects run
  have cover := compileCut_covers start (plan_sound ev)
  exact ⟨fun a ha => cover.roots a (sub a ha), cover.edges, cover.linear⟩

theorem flow_reachable_covered {m : Watermark} {flow : Flow} {env : Values}
    {h after : Heap} {ctx : Context} {a : Address} (start : AtCheckpoint m env h)
    (run : RunFlow m flow env h ctx after) (live : Reachable ctx after a) :
    (compileCut flow.block.plan).contains (age m a) := by
  obtain ⟨out, expanded, ev, sub⟩ := run_flow_projects run
  apply reachable_covered start ev
  induction live with
  | root hr => exact .root (sub _ hr)
  | edge _ read edge ih => exact .edge ih read edge

theorem flow_rewind_safe {m : Watermark} {flow : Flow} {env : Values}
    {h after : Heap} {ctx : Context} (start : AtCheckpoint m env h)
    (run : RunFlow m flow env h ctx after) (ok : flow.scan (fun _ => false) = true) :
    (∀ a, Reachable ctx after a → Retained m a ∧ Reachable ctx (rewind after m) a ∧
        readCell (rewind after m) a = readCell after a) ∧
    (∀ a c, readCell after a = some c → c.linear = true →
        readCell (rewind after m) a = some c) := by
  rw [flow_scan_eq, accepts_iff_checkCut] at ok
  have safe := checkCut_sound (flow_covers start run) ok
  exact ⟨fun _ live => rewind_safety safe live,
         fun _ _ read lin => (retained_read (safe.obligations _ _ read lin)).trans read⟩

-- Replay a whole checkpoint interval against the shared table. Its other
-- live marks can change at every statement. The source checker requires
-- the selected mark to remain directly bound until this rewind.
inductive Interval where
  | rewind (result locals outputs handlers : Uses)
  | stmt (marks : List Nat) (writes : Nat → Mutation) (bs : PatternRows) (tail : Interval)

def Interval.project (i : Nat) : Interval → Flow
  | .rewind r l o h => .rewind r l o h
  | .stmt _ w bs tail => .stmt (w i) (projectRows bs i) (tail.project i)

def Interval.active (i : Nat) : Interval → Prop
  | .rewind .. => True
  | .stmt marks _ _ tail => i ∈ marks ∧ tail.active i

def classifyRows (bs : PatternRows) : PatternRows :=
  bs.map fun (n, expr) => (n, fun i => (expr i).classify)

def Interval.scan (i : Nat) (rows : Table) : Interval → Bool
  | .rewind r l o h =>
    let dead := isYoung rows i
    !(r.report dead || l.report dead || o.report dead || h.report dead)
  | .stmt marks w bs tail =>
    !(w i).mayWrite && tail.scan i (bindRows rows marks (classifyRows bs))

theorem interval_scan_eq {i : Nat} {p : Interval} (live : p.active i) (rows : Table) :
    p.scan i rows = (p.project i).scan (isYoung rows i) := by
  induction p generalizing rows with
  | rewind => rfl
  | stmt marks w bs tail ih =>
    obtain ⟨here, later⟩ := live
    rw [Interval.scan, ih later, bind_rows_eq _ _ _ here, Interval.project, Flow.scan]
    simp only [classifyRows, projectRows, classifyBindings, List.map_map, Function.comp_def]

theorem interval_rewind_safe {i : Nat} {p : Interval} {rows : Table}
    {m : Watermark} {env : Values} {h after : Heap} {ctx : Context}
    (live : p.active i) (fresh : isYoung rows i = fun _ => false)
    (start : AtCheckpoint m env h) (run : RunFlow m (p.project i) env h ctx after)
    (ok : p.scan i rows = true) :
    (∀ a, Reachable ctx after a → Retained m a ∧ Reachable ctx (rewind after m) a ∧
        readCell (rewind after m) a = readCell after a) ∧
    (∀ a c, readCell after a = some c → c.linear = true →
        readCell (rewind after m) a = some c) := by
  rw [interval_scan_eq live, fresh] at ok
  exact flow_rewind_safe start run ok

/-! Type-directed classification at an active cut. A product is also the
spine of type arguments of a named aggregate. A row consists of labelled
instances and their type arguments. A closure's visible signature and
its free environment are checked separately by the visitor. -/
inductive CapShape where
  | empty
  | key (label : Nat)
  | storage (label : Nat) (payload : CapShape)
  | pair (left right : CapShape)
  | effect (label : Option Nat) (args : CapShape)
  | function (parameters result effects : CapShape)

def CapShape.labels : CapShape → List Nat
  | .empty => []
  | .key r => [r]
  | .storage r t => r :: t.labels
  | .pair l r => l.labels ++ r.labels
  | .effect name args => name.toList ++ args.labels
  | .function p t e => p.labels ++ t.labels ++ e.labels

def CapShape.branded (cap : Nat) : CapShape → Bool
  | .empty => false
  | .key r => r == cap
  | .storage r t => r == cap || t.branded cap
  | .pair l r => l.branded cap || r.branded cap
  | .effect name args => name == some cap || args.branded cap
  | .function p t e => e.branded cap || p.branded cap || t.branded cap

-- A reference is a publication channel for the capabilities in its
-- payload. A key alone cannot be used to overwrite a cell.
def CapShape.channels : CapShape → List Nat
  | .storage _ t => t.labels
  | .pair l r => l.channels ++ r.channels
  | .function p t e => p.labels ++ t.labels ++ e.labels
  | _ => []

def CapShape.mutableAt (cap : Nat) : CapShape → Bool
  | .storage _ t => t.branded cap
  | .pair l r => l.mutableAt cap || r.mutableAt cap
  | .function p t e => (CapShape.function p t e).branded cap
  | _ => false

theorem branded_iff (t : CapShape) (cap : Nat) :
    t.branded cap = true ↔ cap ∈ t.labels := by
  induction t with
  | effect name args ih => cases name <;> simp [CapShape.branded, CapShape.labels, ih] <;> grind
  | _ => simp_all [CapShape.branded, CapShape.labels] <;> grind

theorem mutableAt_iff (t : CapShape) (cap : Nat) :
    t.mutableAt cap = true ↔ cap ∈ t.channels := by
  induction t <;> simp_all [CapShape.mutableAt, CapShape.channels, branded_iff, CapShape.labels]

theorem channel_branded (t : CapShape) (cap : Nat) (write : t.mutableAt cap = true) :
    t.branded cap = true := by
  induction t <;> simp_all [CapShape.mutableAt, CapShape.branded] <;> grind

-- A typed binding can hide a free environment even when no label is
-- present in the visible function type. These are the two tests at a
-- closure: mark a branded result young or report an invisible capture.
def hiddenCapture (cap : Nat) (signature captured : CapShape) : Bool :=
  !signature.branded cap && captured.branded cap

theorem capture_classified (cap : Nat) (sig env : CapShape) :
    (sig.branded cap || hiddenCapture cap sig env) = true ↔
    cap ∈ sig.labels ++ env.labels := by
  rw [List.mem_append, ← branded_iff, ← branded_iff]
  unfold hiddenCapture
  cases sig.branded cap <;> simp

-- Concrete typed roots. The storage case contains the pointer itself.
-- The heap step of Reachable follows its payload, including back edges.
inductive Holds : CapShape → List Address → Prop where
  | none : Holds t []
  | key (a : Address) : Holds (.key a.region) [a]
  | storage (a : Address) : Holds (.storage a.region t) [a]
  | pair : Holds l xs → Holds r ys → Holds (.pair l r) (xs ++ ys)
  | field : Holds t xs → Holds (.pair l t) xs
  | variant : Holds t xs → Holds (.pair t r) xs
  | capture : Holds t xs → Holds (.pair (.function p v e) t) xs

theorem held_brand {t : CapShape} {xs : List Address} (holds : Holds t xs)
    {a : Address} (member : a ∈ xs) : t.branded a.region = true := by
  induction holds with
  | none => simp at member
  | key | storage => simp only [List.mem_singleton] at member; subst a; simp [CapShape.branded]
  | pair _ _ hl hr =>
    rw [CapShape.branded, Bool.or_eq_true]
    exact (List.mem_append.mp member).imp hl hr
  | field _ ih | variant _ ih | capture _ ih => simp [CapShape.branded, ih member]

theorem unbranded_retained {t : CapShape} {xs : List Address} {m : Watermark}
    (holds : Holds t xs) (clear : t.branded m.region = false) :
    ∀ a ∈ xs, Retained m a := by
  intro a member eq
  have found := held_brand holds member
  simp [eq, clear] at found

-- The binding visitor treats exact names as aliases of their old
-- environment, and all other expressions by type. A batch can shadow
-- names on either side of the tuple, including repeated names.
inductive SourceValue where
  | name (n : Nat)
  | value (t : CapShape)

def SourceValue.origin (cap : Nat) : SourceValue → Origin
  | .name n => .alias n
  | .value t => if t.branded cap then .branded else .plain

inductive Evaluated (env : Values) : SourceValue → List Address → Prop where
  | name (n) : Evaluated env (.name n) (env n)
  | value : Holds t xs → Evaluated env (.value t) xs
  -- In `let (x, y) = pair`, the checker uses the source `pair` for
  -- both names, but each concrete binding keeps only its own fields.
  | project : Evaluated env e xs → ys ⊆ xs → Evaluated env e ys

theorem typed_origin_safe {m : Watermark} {env : Values} {y : Young}
    {e : SourceValue} {xs : List Address} (tracks : Tracks m env y)
    (run : Evaluated env e xs) (clear : (e.origin m.region).may y = false) :
    ∀ a ∈ xs, Retained m a := by
  induction run with
  | name n => exact tracks n clear
  | project _ sub ih => exact fun a ha => ih clear a (sub ha)
  | value held =>
    simp [SourceValue.origin] at clear
    split at clear
    · contradiction
    · exact unbranded_retained held (Bool.eq_false_iff.mpr (by assumption))

abbrev SourceBindings := List (Nat × SourceValue)

def bindingOrigins (cap : Nat) (bs : SourceBindings) : Bindings :=
  bs.map fun (n, e) => (n, e.origin cap)

inductive BoundValues (env : Values) : SourceBindings → Values → Prop where
  | nil : BoundValues env [] env
  | cons : Evaluated env e xs → BoundValues env rest out →
      BoundValues env ((n, e) :: rest) (install out n xs)
  -- Implementations can install components in either order. This
  -- matters when more than one component binds the same name.
  | permute : List.Perm bs cs → BoundValues env cs out → BoundValues env bs out

theorem typed_batch_safe {m : Watermark} {env out : Values} {y : Young}
    {bs : SourceBindings} (tracks : Tracks m env y) (run : BoundValues env bs out) :
    Tracks m out (bindCut y (bindingOrigins m.region bs)) := by
  induction run with
  | nil => simpa [bindingOrigins, bindCut, Tracks] using tracks
  | permute perm _ ih =>
    have reordering := perm.map (fun (b : Nat × SourceValue) => (b.1, b.2.origin m.region))
    simp only [bindingOrigins, bindCut_perm reordering]
    exact ih
  | @cons e xs rest out n ev _ ih =>
    intro k
    by_cases h : n = k
    · subst k
      intro clear
      have cold : (e.origin m.region).may y = false := by
        cases h : (e.origin m.region).may y with
        | false => rfl
        | true => simp [bindingOrigins, bindCut, h] at clear
      simpa [install] using typed_origin_safe tracks ev cold
    · simpa [bindingOrigins, bindCut, install, h, Ne.symm h] using ih k

-- The typed visitor can split a tuple initializer against a tuple
-- pattern. In every other case (including constructors and tuple
-- variables) each name inherits the origin of the entire initializer.
inductive Binder where
  | group (names : List Nat)
  | tuple (left right : Binder)

def Binder.names : Binder → List Nat
  | .group ns => ns
  | .tuple l r => l.names ++ r.names

inductive Initializer where
  | atom (source : SourceValue)
  | tuple (ty : CapShape) (left right : Initializer)

def Initializer.source : Initializer → SourceValue
  | .atom e => e
  | .tuple t _ _ => .value t

def components : Binder → Initializer → SourceBindings
  | .tuple p q, .tuple _ x y => components p x ++ components q y
  | p, x => p.names.map fun n => (n, x.source)

-- Only the fields selected by each name enter the environment. Selection
-- includes dropping fields, reordering constructor fields and nesting.
abbrev Fields := List (Nat × List Address)

def putFields (fields : Fields) (env : Values) : Values :=
  fields.foldr (fun (n, xs) rest => install rest n xs) env

inductive SelectFields (xs : List Address) : List Nat → Fields → Prop where
  | nil : SelectFields xs [] []
  | cons : ys ⊆ xs → SelectFields xs ns rest → SelectFields xs (n :: ns) ((n, ys) :: rest)

inductive Matched (env : Values) : Binder → Initializer → Fields → Prop where
  | group : Evaluated env x.source xs → SelectFields xs ns fields →
      Matched env (.group ns) x fields
  | atom : Evaluated env e xs → SelectFields xs p.names fields →
      Matched env p (.atom e) fields
  | tuple : Matched env p x l → Matched env q y r →
      Matched env (.tuple p q) (.tuple t x y) (l ++ r)

theorem selected_bindings {env out : Values} {xs : List Address} {e : SourceValue}
    {ns : List Nat} {fields : Fields} {rest : SourceBindings}
    (source : Evaluated env e xs) (fieldsOk : SelectFields xs ns fields)
    (tail : BoundValues env rest out) :
    BoundValues env ((ns.map fun n => (n, e)) ++ rest) (putFields fields out) := by
  induction fieldsOk with
  | nil => exact tail
  | cons sub _ ih => exact .cons (.project source sub) ih

theorem components_bind {env out : Values} {p : Binder} {x : Initializer}
    {fields : Fields} {rest : SourceBindings} (run : Matched env p x fields)
    (tail : BoundValues env rest out) :
    BoundValues env (components p x ++ rest) (putFields fields out) := by
  induction run generalizing rest out with
  | group source selected => exact selected_bindings source selected tail
  | atom source selected =>
    simp only [components, Initializer.source]
    exact selected_bindings source selected tail
  | tuple _ _ left right =>
    simp only [components, List.append_assoc, putFields, List.foldr_append]
    exact left (right tail)

theorem matched_batch {env : Values} {p : Binder} {x : Initializer} {fields : Fields}
    (run : Matched env p x fields) : BoundValues env (components p x) (putFields fields env) := by
  simpa using components_bind run .nil

theorem matched_components_safe {env : Values} {m : Watermark} {y : Young}
    {p : Binder} {x : Initializer} {fields : Fields}
    (tracks : Tracks m env y) (run : Matched env p x fields) :
    Tracks m (putFields fields env) (bindCut y (bindingOrigins m.region (components p x))) :=
  typed_batch_safe tracks (matched_batch run)

-- A validated source run carries the values and types of binding
-- expressions. No predicate on the ages of the resulting roots is assumed.
inductive TypedRun (m : Watermark) : Flow → Values → Heap → Context → Heap → Prop where
  | rewind {env : Values} {r l o h : Uses} {ctx : Context} {heap : Heap} :
      Reads env r ctx.result → Reads env l ctx.locals →
      Reads env o ctx.outputs → Reads env h ctx.handlers →
      TypedRun m (.rewind r l o h) env heap ctx heap
  | stmt : Executes m w heap mid → BoundValues env bs env' →
      TypedRun m tail env' mid ctx after →
      TypedRun m (.stmt w (bindingOrigins m.region bs) tail) env heap ctx after

theorem reading_cold {env : Values} {y : Young} {m : Watermark}
    {u : Uses} {xs : List Address} (tracks : Tracks m env y) (read : Reads env u xs)
    (cold : (aliases u.free).may y = false) : ∀ a ∈ xs, Retained m a := by
  intro a member
  exact origin_sound tracks (aliases_produce env u.free) cold a (reads_covered read a member)

theorem classified_types (cap : Nat) (bs : SourceBindings) :
    classifyBindings (bindingOrigins cap bs) = bindingOrigins cap bs := by
  induction bs with
  | nil => rfl
  | cons b bs ih =>
    obtain ⟨n, e⟩ := b
    cases e with
    | name => simp [classifyBindings, bindingOrigins, SourceValue.origin, Origin.classify] at ih ⊢
              exact ih
    | value t =>
      cases h : t.branded cap <;>
        simp [classifyBindings, bindingOrigins, SourceValue.origin, Origin.classify,
              Origin.may, h] at ih ⊢ <;> exact ih

theorem typed_roots {m : Watermark} {p : Flow} {env : Values} {y : Young}
    {h after : Heap} {ctx : Context} (tracks : Tracks m env y)
    (run : TypedRun m p env h ctx after) :
    Executes m p.block.plan.effects h after ∧
    (p.block.plan.roots.may (scanCut y p.block.plan.lets) = false →
      ∀ a ∈ ctx.roots, Retained m a) := by
  induction run generalizing y with
  | rewind r l o h =>
    refine ⟨.skip, ?_⟩
    intro cold a member
    simp only [Flow.block, CutBlock.plan, CutPlan.roots, scanCut, Origin.may,
               Bool.or_eq_false_iff] at cold
    simp only [Context.roots, List.mem_append] at member
    rcases member with ((hr | hl) | ho) | hh
    · exact reading_cold tracks r cold.1.1.1 a hr
    · exact reading_cold tracks l cold.1.1.2 a hl
    · exact reading_cold tracks o cold.1.2 a ho
    · exact reading_cold tracks h cold.2 a hh
  | stmt w bindings _ ih =>
    have rest := ih (typed_batch_safe tracks bindings)
    refine ⟨.seq w rest.1, ?_⟩
    simpa only [Flow.block, CutBlock.plan, CutPlan.roots, scanCut, classified_types] using rest.2

theorem typed_covers {m : Watermark} {p : Flow} {env : Values}
    {h after : Heap} {ctx : Context} (start : AtCheckpoint m env h)
    (run : TypedRun m p env h ctx after) :
    Covers (compileCut p.block.plan) m ctx after := by
  have tracks : Tracks m env (fun _ => false) :=
    fun n _ b hb => before_floor start (start.locals n b hb)
  obtain ⟨effects, cold⟩ := typed_roots tracks run
  exact cover_from_roots start effects cold

theorem typed_reachable_covered {m : Watermark} {p : Flow} {env : Values}
    {h after : Heap} {ctx : Context} {a : Address} (start : AtCheckpoint m env h)
    (run : TypedRun m p env h ctx after) (live : Reachable ctx after a) :
    (compileCut p.block.plan).contains (age m a) :=
  summary_reaches (typed_covers start run) live

theorem typed_interval_safe {i : Nat} {p : Interval} {rows : Table}
    {m : Watermark} {env : Values} {h after : Heap} {ctx : Context}
    (live : p.active i) (fresh : isYoung rows i = fun _ => false)
    (start : AtCheckpoint m env h) (run : TypedRun m (p.project i) env h ctx after)
    (ok : p.scan i rows = true) : CanRewind ctx after m := by
  rw [interval_scan_eq live, fresh, flow_scan_eq, accepts_iff_checkCut] at ok
  exact checkCut_sound (typed_covers start run) ok

/-! Classifying the effects visited between a checkpoint and a rewind.
    A direct call can write through a storage argument, including one
    nested in a tuple. A method can retain a handle in its receiver.
    For a closure, record invisible captures when the closure is built
    and check its visible signature when called. The checks are per
    argument and are combined by the expression traversal. -/

inductive Channel : CapShape → List Address → Prop where
  | storage : Holds t xs → Channel (.storage r t) xs
  | left : Channel l xs → Channel (.pair l r) xs
  | right : Channel r xs → Channel (.pair l r) xs
  | parameter : Holds p xs → Channel (.function p t e) xs
  | result : Holds t xs → Channel (.function p t e) xs
  | effect : Holds args xs → Channel (.function p t (.effect label args)) xs

theorem channel_carries {t : CapShape} {xs : List Address} {a : Address}
    (ch : Channel t xs) (mem : a ∈ xs) : t.mutableAt a.region = true := by
  induction ch with
  | storage h => exact held_brand h mem
  | left _ ih | right _ ih => simp [CapShape.mutableAt, ih mem]
  | parameter h | result h | effect h =>
    simp [CapShape.mutableAt, CapShape.branded, held_brand h mem]

inductive Receiver where
  | named
  | method (object : CapShape)
  | indirect

inductive WriteSite where
  | assign (value : CapShape)
  | handler (initial : CapShape)
  | capture (signature environment : CapShape)
  | invoke (signature : CapShape)
  | argument (receiver : Receiver) (ty : CapShape) (inoutArg stored : Bool)

def WriteSite.observe (cap : Nat) : WriteSite → Bool
  | .assign t | .handler t | .invoke t => t.branded cap
  | .capture sig env => hiddenCapture cap sig env
  | .argument receiver t inoutArg store =>
    t.branded cap && (inoutArg || store || match receiver with
      | .named => t.mutableAt cap
      | .method object => object.branded cap
      | .indirect => false)

/-! The Vesper free-name walk adds bound names on scope entry and
    restores the previous trail on exit. Rust instead removes those names
    on the way back up. Keep the type of each occurrence, including
    occurrences of the same spelling inside a shadowing scope. -/
inductive TypedUses where
  | empty
  | name (n : Nat) (ty : CapShape)
  | both (first second : TypedUses)
  | scope (names : List Nat) (body : TypedUses)
  | choice (left right : TypedUses)
  | loop (body : TypedUses)

def TypedUses.erase : TypedUses → Uses
  | .empty => .empty
  | .name n _ => .name n
  | .both p q => .both p.erase q.erase
  | .scope ns p => .scope ns p.erase
  | .choice p q => .choice p.erase q.erase
  | .loop p => .loop p.erase

def TypedUses.walk (bound : List Nat) : TypedUses → List Nat
  | .empty => []
  | .name n _ => if n ∈ bound then [] else [n]
  | .both p q | .choice p q => p.walk bound ++ q.walk bound
  | .scope ns p => p.walk (ns ++ bound)
  | .loop p => p.walk bound

theorem walk_free (u : TypedUses) (bound : List Nat) (n : Nat) :
    n ∈ u.walk bound ↔ n ∈ u.erase.free ∧ n ∉ bound := by
  induction u generalizing bound with
  | empty => simp [TypedUses.walk, TypedUses.erase, Uses.free]
  | name k t => by_cases h : k ∈ bound <;>
      simp [TypedUses.walk, TypedUses.erase, Uses.free, h] <;> grind
  | scope ns p ih =>
    simp [TypedUses.walk, TypedUses.erase, Uses.free, ih, and_assoc]
  | loop _ ih => exact ih _
  | both _ _ ih₁ ih₂ | choice _ _ ih₁ ih₂ =>
    simp [TypedUses.walk, TypedUses.erase, Uses.free, ih₁, ih₂, or_and_right]

theorem walk_reports (u : TypedUses) (dead : Young) :
    (u.walk []).any dead = u.erase.report dead := by
  apply Bool.eq_iff_iff.mpr
  rw [← Bool.not_eq_false, ← Bool.not_eq_false, report_iff_free]
  simp [walk_free]

def TypedUses.nodes : TypedUses → List (Nat × CapShape)
  | .empty => []
  | .name n t => [(n, t)]
  | .both p q | .choice p q => p.nodes ++ q.nodes
  | .scope _ p | .loop p => p.nodes

-- Only the part of a use reading the outer environment contributes
-- to capture. A local use reads no component of that environment.
def TypedUses.typed (env : Values) : TypedUses → Prop
  | .empty => True
  | .name n t => Holds t (env n)
  | .both p q | .choice p q => p.typed env ∧ q.typed env
  | .scope ns p => p.typed (fun n => if n ∈ ns then [] else env n)
  | .loop p => p.typed env

theorem typed_use {u : TypedUses} {env : Values} {n : Nat}
    (types : u.typed env) (used : n ∈ u.erase.free) :
    ∃ t, (n, t) ∈ u.nodes ∧ Holds t (env n) := by
  induction u generalizing env with
  | empty => simp [TypedUses.erase, Uses.free] at used
  | name k t =>
    simp [TypedUses.erase, Uses.free] at used
    subst k
    exact ⟨t, by simp [TypedUses.nodes], types⟩
  | loop _ ih => exact ih types used
  | scope ns p ih =>
    simp [TypedUses.erase, Uses.free] at used
    obtain ⟨t, found, held⟩ := ih (env := fun k => if k ∈ ns then [] else env k) types used.1
    exact ⟨t, found, by simpa [used.2] using held⟩
  | both _ _ ih₁ ih₂ | choice _ _ ih₁ ih₂ =>
    simp [TypedUses.erase, Uses.free] at used
    simp only [TypedUses.typed] at types
    rcases used with left | right
    · obtain ⟨t, found, held⟩ := ih₁ types.1 left
      exact ⟨t, List.mem_append_left _ found, held⟩
    · obtain ⟨t, found, held⟩ := ih₂ types.2 right
      exact ⟨t, List.mem_append_right _ found, held⟩

def captureShape (free : List Nat) : List (Nat × CapShape) → CapShape
  | [] => .empty
  | (n, t) :: rest =>
    if n ∈ free then .pair t (captureShape free rest) else captureShape free rest

theorem capture_shape_hit {free : List Nat} {n : Nat} {t : CapShape} {cap : Nat}
    {nodes : List (Nat × CapShape)} (useSite : (n, t) ∈ nodes) (external : n ∈ free)
    (brand : t.branded cap = true) : (captureShape free nodes).branded cap = true := by
  induction nodes with
  | nil => simp at useSite
  | cons node rest ih =>
    obtain ⟨k, ty⟩ := node
    rcases List.mem_cons.mp useSite with same | later
    · cases same
      simp [captureShape, external, CapShape.branded, brand]
    · by_cases h : k ∈ free <;> simp [captureShape, h, CapShape.branded, ih later]

def closureSite (sig : CapShape) (u : TypedUses) : WriteSite :=
  .capture sig (captureShape (u.walk []) u.nodes)

-- Derive the environment test from the actual read, with no premise
-- that a precomputed list of captures contains the handle.
theorem closure_read_covered {u : TypedUses} {env : Values} {xs : List Address} {a : Address}
    (sig : CapShape) (types : u.typed env) (run : Reads env u.erase xs) (mem : a ∈ xs) :
    (sig.branded a.region || (closureSite sig u).observe a.region) = true := by
  obtain ⟨n, used, held⟩ := List.mem_flatMap.mp (reads_covered run a mem)
  obtain ⟨t, found, shape⟩ := typed_use types used
  have free : n ∈ u.walk [] := (walk_free u [] n).mpr ⟨used, by simp⟩
  have brand := capture_shape_hit found free (held_brand shape held)
  simp [closureSite, WriteSite.observe, hiddenCapture, brand]

-- Typed operations that can add edges, independently of the Boolean
-- test. A type-visible capture flows through a normal typed binding.
inductive Stores (cap : Nat) : WriteSite → List Address → Prop where
  | assign : Holds t xs → Stores cap (.assign t) xs
  | handler : Holds t xs → Stores cap (.handler t) xs
  | capture : cap ∉ sig.labels → Holds env xs → Stores cap (.capture sig env) xs
  | invoke : Channel sig xs → Stores cap (.invoke sig) xs
  | inoutArg : Holds t xs → Stores cap (.argument r t true s) xs
  | stored : Holds t xs → Stores cap (.argument r t b true) xs
  | receiver : Holds obj xs → Holds t xs → Stores cap (.argument (.method obj) t b s) xs
  | direct : Channel t xs → Stores cap (.argument .named t b s) xs

theorem observed_store {cap : Nat} {site : WriteSite} {xs : List Address} {a : Address}
    (store : Stores cap site xs) (mem : a ∈ xs) (same : a.region = cap) :
    site.observe cap = true := by
  subst cap
  cases store with
  | assign h | handler h => exact held_brand h mem
  | capture absent h =>
    rw [← branded_iff] at absent
    simp [WriteSite.observe, hiddenCapture, absent, held_brand h mem]
  | invoke h => exact channel_branded _ _ (channel_carries h mem)
  | inoutArg h | stored h => simp [WriteSite.observe, held_brand h mem]
  | receiver obj h => simp [WriteSite.observe, held_brand obj mem, held_brand h mem]
  | direct ch =>
    have writes := channel_carries ch mem
    simp [WriteSite.observe, writes, channel_branded _ _ writes]

def WriteSite.origin (cap : Nat) (site : WriteSite) : Origin :=
  if site.observe cap then .branded else .plain

theorem published_store {m : Watermark} {site : WriteSite} {xs : List Address}
    (store : Stores m.region site xs) : Published m (site.origin m.region) xs := by
  unfold WriteSite.origin
  split
  · exact .known (env := fun _ => []) (.branded xs)
  · rename_i off
    exact .other fun _ mem same => off (observed_store store mem same)

-- A source expression's traversal inspects both branches and the
-- loop body. At runtime an untaken write need not occur, and the body
-- can execute many times. A scoped linear allocation pairs its take.
inductive EffectsTree where
  | pure
  | write (site : WriteSite)
  | allocate
  | consume
  | owning (body : EffectsTree)
  | nested
  | seq (left right : EffectsTree)
  | branch (left right : EffectsTree)
  | loop (body : EffectsTree)

def EffectsTree.observe (cap : Nat) : EffectsTree → Bool
  | .pure | .allocate | .consume | .nested => false
  | .write site => site.observe cap
  | .owning body | .loop body => body.observe cap
  | .seq l r | .branch l r => l.observe cap || r.observe cap

def EffectsTree.lower (cap : Nat) : EffectsTree → Mutation
  | .pure => .skip
  | .write site => .publish (site.origin cap)
  | .allocate => .allocate
  | .consume => .consume
  | .owning body => .owning (body.lower cap)
  | .nested => .nestedRewind
  | .seq l r => .seq (l.lower cap) (r.lower cap)
  | .branch l r => .branch (l.lower cap) (r.lower cap)
  | .loop body => .loop (body.lower cap)

theorem observe_eq (cap : Nat) (tree : EffectsTree) :
    tree.observe cap = (tree.lower cap).mayWrite := by
  induction tree with
  | write site =>
    cases h : site.observe cap <;>
      simp [EffectsTree.observe, EffectsTree.lower, Mutation.mayWrite, WriteSite.origin,
            Origin.may, h]
  | _ => simp_all [EffectsTree.observe, EffectsTree.lower, Mutation.mayWrite]

inductive Happens (m : Watermark) : EffectsTree → Heap → Heap → Prop where
  | pure : Happens m .pure h h
  | noWrite : Happens m (.write site) h h
  | write : readCell h a = some c → Stores m.region site xs →
      Happens m (.write site) h (publish h a c grow xs)
  | allocate : m.floor ≤ (h m.region).length →
      Happens m .allocate h (appendCell h m.region ⟨xs, false⟩)
  | consume : Happens m .consume h (writeCell h a none)
  | owning : m.floor ≤ (h m.region).length →
      Happens m p (appendCell h m.region ⟨xs, true⟩) out →
      Happens m (.owning p) h (writeCell out (tip h m) none)
  | nested : Happens m .nested h (rewind h inner)
  | seq : Happens m p h mid → Happens m q mid out → Happens m (.seq p q) h out
  | left : Happens m p h out → Happens m (.branch p q) h out
  | right : Happens m q h out → Happens m (.branch p q) h out
  | stop : Happens m (.loop p) h h
  | iterate : Happens m p h mid → Happens m (.loop p) mid out → Happens m (.loop p) h out

theorem effects_project {m : Watermark} {tree : EffectsTree} {h out : Heap}
    (run : Happens m tree h out) : Executes m (tree.lower m.region) h out := by
  induction run with
  | pure => exact .skip
  | noWrite => exact .noWrite
  | write read stores => exact .publish read (published_store stores)
  | allocate floor => exact .allocate floor
  | consume => exact .consume
  | owning floor _ ih => exact .owning floor ih
  | nested => exact .nestedRewind
  | seq _ _ ih₁ ih₂ => exact .seq ih₁ ih₂
  | left _ ih => exact .left ih
  | right _ ih => exact .right ih
  | stop => exact .stop
  | iterate _ _ ih₁ ih₂ => exact .iterate ih₁ ih₂

-- A checked block, before the traversal turns its statements into
-- origins and heap effects. Binding types come from the pre-binding
-- environment, including every element of a simultaneous pattern.
inductive CheckedBlock where
  | rewind (result locals outputs handlers : Uses)
  | stmt (tree : EffectsTree) (bindings : SourceBindings) (tail : CheckedBlock)

def CheckedBlock.scan (cap : Nat) (young : Young) : CheckedBlock → Bool
  | .rewind r l o h => !(r.report young || l.report young || o.report young || h.report young)
  | .stmt tree bs tail =>
    !tree.observe cap && tail.scan cap (bindCut young (bindingOrigins cap bs))

def CheckedBlock.lower (cap : Nat) : CheckedBlock → Flow
  | .rewind r l o h => .rewind r l o h
  | .stmt tree bs tail =>
    .stmt (tree.lower cap) (bindingOrigins cap bs) (tail.lower cap)

theorem checked_scan_eq (block : CheckedBlock) (cap : Nat) (young : Young) :
    block.scan cap young = (block.lower cap).scan young := by
  induction block generalizing young with
  | rewind => rfl
  | stmt tree bs _ ih =>
    simp only [CheckedBlock.scan, CheckedBlock.lower, Flow.scan, observe_eq, classified_types, ih]

inductive CheckedRun (m : Watermark) : CheckedBlock → Values → Heap → Context → Heap → Prop where
  | rewind {env : Values} {r l o h : Uses} {ctx : Context} {heap : Heap} :
      Reads env r ctx.result → Reads env l ctx.locals →
      Reads env o ctx.outputs → Reads env h ctx.handlers →
      CheckedRun m (.rewind r l o h) env heap ctx heap
  | stmt : Happens m tree heap mid → BoundValues env bs env' →
      CheckedRun m tail env' mid ctx after →
      CheckedRun m (.stmt tree bs tail) env heap ctx after

theorem checked_projects {m : Watermark} {p : CheckedBlock} {env : Values}
    {h after : Heap} {ctx : Context} (run : CheckedRun m p env h ctx after) :
    TypedRun m (p.lower m.region) env h ctx after := by
  induction run with
  | rewind r l o h => exact .rewind r l o h
  | stmt effect bound _ ih => exact .stmt (effects_project effect) bound ih

theorem checked_reachable_covered {m : Watermark} {p : CheckedBlock} {env : Values}
    {h after : Heap} {ctx : Context} {a : Address} (start : AtCheckpoint m env h)
    (run : CheckedRun m p env h ctx after) (live : Reachable ctx after a) :
    (compileCut (p.lower m.region).block.plan).contains (age m a) :=
  typed_reachable_covered start (checked_projects run) live

theorem checked_block_preserves {m : Watermark} {p : CheckedBlock} {env : Values}
    {h after : Heap} {ctx : Context} (start : AtCheckpoint m env h)
    (run : CheckedRun m p env h ctx after) (ok : p.scan m.region (fun _ => false) = true) :
    (∀ a, Reachable ctx after a → Retained m a ∧ Reachable ctx (rewind after m) a ∧
        readCell (rewind after m) a = readCell after a) ∧
    (∀ a c, readCell after a = some c → c.linear = true →
        readCell (rewind after m) a = some c) := by
  rw [checked_scan_eq, flow_scan_eq, accepts_iff_checkCut] at ok
  have safe := checkCut_sound (typed_covers start (checked_projects run)) ok
  exact ⟨fun _ live => rewind_safety safe live,
         fun _ _ read lin => (retained_read (safe.obligations _ _ read lin)).trans read⟩

/-! A lexical interval starts just after the checkpoint initializer and
ends just before its direct rewind. Each continuation entry lists the
reads of one initializer followed by the names it shadows. Reads through
a new binding are local to the continuation, even when the same name was
dead at the start. Results, live locals, outputs and handler state may
each select a different set of reads from the same continuation. -/
abbrev SuffixReads := List (TypedUses × List Nat)

def scopedReads : SuffixReads → Uses
  | [] => .empty
  | (u, shadow) :: rest => .both u.erase (.scope shadow (scopedReads rest))

def reportDead (collect : TypedUses → List Nat) (dead : Young) : SuffixReads → Bool
  | [] => false
  | (u, shadow) :: rest =>
    (collect u).any dead || reportDead collect (fun n => if n ∈ shadow then false else dead n) rest

theorem free_hit_eq (u : Uses) (dead : Young) : u.free.any dead = u.report dead := by
  apply Bool.eq_iff_iff.mpr
  rw [← Bool.not_eq_false, ← Bool.not_eq_false, report_iff_free]
  simp

theorem report_dead_eq {collect : TypedUses → List Nat}
    (hits : ∀ u d, (collect u).any d = u.erase.report d) (suffix : SuffixReads) (dead : Young) :
    reportDead collect dead suffix = (scopedReads suffix).report dead := by
  induction suffix generalizing dead with
  | nil => rfl
  | cons entry rest ih =>
    obtain ⟨u, names⟩ := entry
    simp only [reportDead, scopedReads, Uses.report, ih, hits]

def rustReads (u : TypedUses) : List Nat := u.erase.free

theorem rust_reports (u : TypedUses) (dead : Young) :
    (rustReads u).any dead = u.erase.report dead := free_hit_eq u.erase dead

-- Flatten the nodes inspected by check_writes. A loop contributes a
-- single body even when its execution visits that body multiple times.
def EffectsTree.sites : EffectsTree → List WriteSite
  | .pure | .allocate | .consume | .nested => []
  | .write site => [site]
  | .owning body | .loop body => body.sites
  | .seq l r | .branch l r => l.sites ++ r.sites

theorem sites_observe_eq (t : EffectsTree) (cap : Nat) :
    t.sites.any (WriteSite.observe cap) = t.observe cap := by
  induction t <;> simp_all [EffectsTree.sites, EffectsTree.observe]

-- Keep the syntax for every mark, rather than precomputing a mutation
-- summary or assuming that the two implementations agree on each step.
inductive Lexical where
  | rewind (result locals outputs handlers : SuffixReads)
  | stmt (active : List Nat) (expr : EffectsTree) (binds : SourceBindings) (rest : Lexical)

def Lexical.block : Lexical → CheckedBlock
  | .rewind r l o h => .rewind (scopedReads r) (scopedReads l) (scopedReads o) (scopedReads h)
  | .stmt _ tree bs rest => .stmt tree bs rest.block

def Lexical.live (i : Nat) : Lexical → Prop
  | .rewind .. => True
  | .stmt marks _ _ rest => i ∈ marks ∧ rest.live i

def Lexical.writes : Lexical → List WriteSite
  | .rewind .. => []
  | .stmt _ tree _ rest => tree.sites ++ rest.writes

-- The Rust visitor accumulates observed writes and per-mark young
-- names while inspecting each statement, then reports dead reads.
def Lexical.visit (cap : Nat) (young : Young) (wrote : Bool) : Lexical → Bool
  | .rewind r l o h =>
    let check := reportDead rustReads young
    !wrote && !(check r || check l || check o || check h)
  | .stmt _ tree bs rest =>
    rest.visit cap (bindCut young (bindingOrigins cap bs)) (wrote || tree.observe cap)

theorem visit_eq (p : Lexical) (cap : Nat) (young : Young) (wrote : Bool) :
    p.visit cap young wrote = (!wrote && p.block.scan cap young) := by
  induction p generalizing young wrote with
  | rewind => simp only [Lexical.visit, Lexical.block, CheckedBlock.scan, report_dead_eq rust_reports]
  | stmt _ _ _ _ ih =>
    simp only [Lexical.visit, Lexical.block, CheckedBlock.scan, ih, Bool.not_or, Bool.and_assoc]

def rowsFor (region : Nat → Nat) (bs : SourceBindings) : PatternRows :=
  bs.map fun (n, rhs) => (n, fun i => rhs.origin (region i))

-- Stage 2 builds live rows while visiting the block. At rewind it
-- revisits the expressions in the interval to inspect their write sites.
def Lexical.readRows (region : Nat → Nat) (i : Nat) (rows : Table) : Lexical → Bool
  | .rewind r l o h =>
    let check := reportDead (TypedUses.walk []) (isYoung rows i)
    !(check r || check l || check o || check h)
  | .stmt marks _ bs rest => rest.readRows region i (bindRows rows marks (rowsFor region bs))

def Lexical.twoPass (p : Lexical) (region : Nat → Nat) (i : Nat) (rows : Table) : Bool :=
  !(p.writes.any (WriteSite.observe (region i))) && p.readRows region i rows

theorem two_pass_eq {p : Lexical} {i : Nat} (live : p.live i) (region : Nat → Nat)
    (rows : Table) : p.twoPass region i rows = p.block.scan (region i) (isYoung rows i) := by
  induction p generalizing rows with
  | rewind =>
    simp [Lexical.twoPass, Lexical.writes, Lexical.readRows, Lexical.block, CheckedBlock.scan,
          report_dead_eq walk_reports]
  | stmt marks tree bs rest ih =>
    obtain ⟨here, later⟩ := live
    have step := ih later (bindRows rows marks (rowsFor region bs))
    rw [bind_rows_eq _ _ _ here] at step
    have batch : projectRows (rowsFor region bs) i = bindingOrigins (region i) bs := by
      simp [projectRows, rowsFor, bindingOrigins, Function.comp_def]
    rw [batch] at step
    simp only [Lexical.twoPass, Lexical.writes, Lexical.readRows, List.any_append, sites_observe_eq,
      Bool.not_or, Bool.and_assoc, Lexical.block, CheckedBlock.scan] at step ⊢
    rw [step]

theorem visitors_agree {p : Lexical} {i : Nat} (live : p.live i) (region : Nat → Nat)
    (rows : Table) :
    p.twoPass region i rows = p.visit (region i) (isYoung rows i) false := by
  rw [two_pass_eq live, visit_eq]
  simp

theorem lexical_rewind_safe {p : Lexical} {i : Nat} {region : Nat → Nat} {rows : Table}
    {m : Watermark} {env : Values} {h after : Heap} {ctx : Context}
    (live : p.live i) (brand : region i = m.region) (fresh : isYoung rows i = fun _ => false)
    (start : AtCheckpoint m env h) (run : CheckedRun m p.block env h ctx after)
    (ok : p.twoPass region i rows = true ∨ p.visit m.region (fun _ => false) false = true) :
    (∀ a, Reachable ctx after a → Retained m a ∧ Reachable ctx (rewind after m) a ∧
        readCell (rewind after m) a = readCell after a) ∧
    (∀ a c, readCell after a = some c → c.linear = true →
        readCell (rewind after m) a = some c) := by
  rw [two_pass_eq live, brand, fresh, visit_eq] at ok
  exact checked_block_preserves start run (by simpa using ok)

-- Select a mark in the containing block, starting with no live names.
-- The right-hand sides and patterns are still separate at this point.
-- A checkpoint is present only for a direct, typed call with a plain
-- binder. A close is a direct consume (commit or rewind) of a name.
structure SourceStep where
  pattern : Binder
  rhs : Initializer
  tree : EffectsTree
  checkpoint : Option (Nat × Nat)
  close : Option Nat

def SourceStep.opens (s : SourceStep) (name : Nat) : Option Nat :=
  match s.checkpoint with
  | some (n, cap) => if n = name then some cap else none
  | none => none

def SourceStep.hides (s : SourceStep) (name : Nat) : Bool :=
  s.close == some name || s.pattern.names.contains name

def SourceStep.keeps (s : SourceStep) (name : Nat) : Prop :=
  s.opens name = none ∧ s.hides name = false

abbrev Window := Nat × List SourceStep

-- A forward scan for one name. Opening a new mark resets its history,
-- including when the same statement shadows an older mark.
def advanceMark (name : Nat) (prior : Option Window) (s : SourceStep) : Option Window :=
  match s.opens name with
  | some cap => some (cap, [])
  | none => if s.hides name then none else prior.map fun w => (w.1, w.2 ++ [s])

def resolveMark (name : Nat) (prior : List SourceStep) : Option Window :=
  prior.foldl (advanceMark name) none

theorem resolve_last (name : Nat) (prior : List SourceStep) (s : SourceStep) :
    resolveMark name (prior ++ [s]) = advanceMark name (resolveMark name prior) s := by
  simp [resolveMark]

theorem resolve_direct {name cap : Nat} {first : SourceStep} {body : List SourceStep}
    (prior : List SourceStep) (opened : first.opens name = some cap)
    (kept : ∀ s ∈ body, s.keeps name) :
    resolveMark name (prior ++ first :: body) = some (cap, body) := by
  have step (w : Window) (xs : List SourceStep) (ok : ∀ s ∈ xs, s.keeps name) :
      xs.foldl (advanceMark name) (some w) = some (w.1, w.2 ++ xs) := by
    induction xs generalizing w with
    | nil => simp
    | cons s rest ih =>
      obtain ⟨fresh, live⟩ := ok s (by simp)
      rw [List.foldl_cons]
      have next := ih (w.1, w.2 ++ [s]) (fun x mem => ok x (by simp [mem]))
      simpa [advanceMark, fresh, live] using next
  unfold resolveMark
  rw [List.foldl_append, List.foldl_cons]
  simp only [advanceMark, opened]
  simpa using step (cap, []) body kept

-- No acceptance based on a name that came from an alias, an outer
-- block, a consumed mark or a shadowed binding.
theorem resolve_origin {name cap : Nat} {prior body : List SourceStep}
    (found : resolveMark name prior = some (cap, body)) :
    ∃ earlier first, prior = earlier ++ first :: body ∧ first.opens name = some cap ∧
      ∀ s ∈ body, s.keeps name := by
  obtain ⟨xs, rfl⟩ : ∃ xs : List SourceStep, prior = xs.reverse :=
    ⟨prior.reverse, by simp⟩
  induction xs generalizing body with
  | nil => simp [resolveMark] at found
  | cons s xs ih =>
    rw [List.reverse_cons, resolve_last] at found
    unfold advanceMark at found
    cases opened : s.opens name with
    | some c =>
      simp [opened] at found
      obtain ⟨rfl, rfl⟩ := found
      exact ⟨xs.reverse, s, by simp, opened, by simp⟩
    | none =>
      cases hidden : s.hides name with
      | true => simp [opened, hidden] at found
      | false =>
        cases prev : resolveMark name xs.reverse with
        | none => simp [opened, hidden, prev] at found
        | some w =>
          obtain ⟨c, rest⟩ := w
          simp [opened, hidden, prev] at found
          obtain ⟨rfl, rfl⟩ := found
          obtain ⟨earlier, first, eq, start, kept⟩ := ih prev
          refine ⟨earlier, first, by simp [eq], start, ?_⟩
          intro x mem
          simp at mem
          rcases mem with h | rfl
          · exact kept x h
          · exact ⟨opened, hidden⟩

theorem resolve_iff (name cap : Nat) (prior body : List SourceStep) :
    resolveMark name prior = some (cap, body) ↔
      ∃ earlier first, prior = earlier ++ first :: body ∧ first.opens name = some cap ∧
        ∀ s ∈ body, s.keeps name := by
  refine ⟨resolve_origin, ?_⟩
  rintro ⟨earlier, first, rfl, start, kept⟩
  exact resolve_direct earlier start kept

-- Project the selected mark out of the table. The same suffix is visible
-- to each kind of root. A use may contribute to more than one of them.
def sourceBlock (name : Nat) (later : SuffixReads) : List SourceStep → Lexical
  | [] => .rewind later later later later
  | s :: rest =>
    .stmt [name] s.tree (components s.pattern s.rhs) (sourceBlock name later rest)

theorem source_live (name : Nat) (later : SuffixReads) (body : List SourceStep) :
    (sourceBlock name later body).live name := by
  induction body <;> simp_all [sourceBlock, Lexical.live]

-- Run the two verdict procedures from the start of the enclosing block.
-- Absence records a rewind that cannot be certified locally.
def sourceVerdicts (name : Nat) (prior : List SourceStep) (later : SuffixReads) :
    Option (Bool × Bool) :=
  (resolveMark name prior).map fun (cap, body) =>
    let p := sourceBlock name later body
    (p.visit cap (fun _ => false) false, p.twoPass (fun _ => cap) name [])

theorem source_agreement (name : Nat) (prior : List SourceStep) (later : SuffixReads)
    {rust stage : Bool} (result : sourceVerdicts name prior later = some (rust, stage)) :
    rust = stage := by
  unfold sourceVerdicts at result
  cases h : resolveMark name prior with
  | none => simp [h] at result
  | some w =>
    obtain ⟨cap, body⟩ := w
    simp only [h, Option.map_some, Option.some.injEq, Prod.mk.injEq] at result
    obtain ⟨rfl, rfl⟩ := result
    exact (visitors_agree (source_live name later body) (fun _ => cap) []).symm

-- Runtime pattern matching is independent of the analysis' flattening
-- of tuple components. The execution need not supply origins or ages.
inductive SourceRun (m : Watermark) (later : SuffixReads) :
    List SourceStep → Values → Heap → Context → Heap → Prop where
  | done {env : Values} {ctx : Context} {heap : Heap} :
      Reads env (scopedReads later) ctx.result → Reads env (scopedReads later) ctx.locals →
      Reads env (scopedReads later) ctx.outputs → Reads env (scopedReads later) ctx.handlers →
      SourceRun m later [] env heap ctx heap
  | next {s : SourceStep} :
      Happens m s.tree heap mid → Matched env s.pattern s.rhs fields →
      SourceRun m later rest (putFields fields env) mid ctx after →
      SourceRun m later (s :: rest) env heap ctx after

theorem source_projects {m : Watermark} {body : List SourceStep} {later : SuffixReads}
    {env : Values} {h after : Heap} {ctx : Context}
    (run : SourceRun m later body env h ctx after) (name : Nat) :
    CheckedRun m (sourceBlock name later body).block env h ctx after := by
  induction run with
  | done r l o h => exact .rewind r l o h
  | next tree matched _ ih => exact .stmt tree (matched_batch matched) ih

theorem source_reachable_covered {m : Watermark} {body : List SourceStep} {later : SuffixReads}
    {env : Values} {h after : Heap} {ctx : Context} {a : Address}
    (start : AtCheckpoint m env h) (run : SourceRun m later body env h ctx after)
    (live : Reachable ctx after a) (name : Nat) :
    (compileCut (((sourceBlock name later body).block.lower m.region).block.plan)).contains
      (age m a) :=
  checked_reachable_covered start (source_projects run name) live

theorem source_rewind_safe {name : Nat} {prior body : List SourceStep} {first : SourceStep}
    {later : SuffixReads} {m : Watermark} {env : Values} {h after : Heap} {ctx : Context}
    {rust stage : Bool} (opened : first.opens name = some m.region)
    (kept : ∀ s ∈ body, s.keeps name)
    (start : AtCheckpoint m env h) (run : SourceRun m later body env h ctx after)
    (result : sourceVerdicts name (prior ++ first :: body) later = some (rust, stage))
    (ok : rust || stage) :
    (∀ a, Reachable ctx after a → Retained m a ∧ Reachable ctx (rewind after m) a ∧
        readCell (rewind after m) a = readCell after a) ∧
    (∀ a c, readCell after a = some c → c.linear = true →
        readCell (rewind after m) a = some c) := by
  simp only [sourceVerdicts, resolve_direct prior opened kept, Option.map_some, Option.some.injEq,
    Prod.mk.injEq] at result
  obtain ⟨rfl, rfl⟩ := result
  apply lexical_rewind_safe (region := fun _ => m.region) (rows := [])
    (source_live name later body) rfl rfl start (source_projects run name)
  exact Or.symm (Bool.or_eq_true_iff.mp ok)

-- The visitors do not log allocations. Their write list can describe a
-- whole execution, even when a linear value is allocated in one statement
-- and taken several statements later. Track individual addresses so two
-- lifetimes may overlap without nesting. An ownership diagnostic permits
-- an outstanding obligation at the end. The other scans still run.
inductive CutTrace (m : Watermark) (sites : List WriteSite) (reported : Bool) :
    Heap → List Address → Heap → Prop where
  | done : CutTrace m sites reported h [] h
  | unspent : reported = true → CutTrace m sites reported h pending h
  | alloc : m.floor ≤ (h m.region).length →
      CutTrace m sites reported (appendCell h m.region ⟨xs, false⟩) pending out →
      CutTrace m sites reported h pending out
  | linear : m.floor ≤ (h m.region).length →
      CutTrace m sites reported (appendCell h m.region ⟨xs, true⟩) (tip h m :: pending) out →
      CutTrace m sites reported h pending out
  | take : readCell h a = some c →
      CutTrace m sites reported (writeCell h a none) (pending.filter (· != a)) out →
      CutTrace m sites reported h pending out
  | inner : (∀ a ∈ pending, Retained inner a) →
      CutTrace m sites reported (rewind h inner) pending out →
      CutTrace m sites reported h pending out
  | store : site ∈ sites → readCell h a = some c → Stores m.region site xs →
      CutTrace m sites reported (publish h a c grow xs) pending out →
      CutTrace m sites reported h pending out

abbrev Balanced (m : Watermark) (sites : List WriteSite) := CutTrace m sites false

theorem balance_live {m : Watermark} {sites : List WriteSite} {h out : Heap}
    {pending : List Address} (run : Balanced m sites h pending out) (a : Address) :
    Owes out a → Owes h a ∧ a ∉ pending := by
  induction run with
  | unspent h => contradiction
  | done => exact fun live => ⟨live, by simp⟩
  | @alloc h xs _ _ floor _ ih =>
    intro live
    obtain ⟨owed, free⟩ := ih live
    exact ⟨no_new_obligations (.allocate (xs := xs) floor) a owed, free⟩
  | @linear h xs _ _ _ _ ih =>
    intro live
    obtain ⟨owed, free⟩ := ih live
    simp only [List.mem_cons, not_or] at free
    exact ⟨by simpa [Owes, read_append_other _ free.1] using owed, free.2⟩
  | @take h b _ _ _ _ _ ih =>
    intro live
    obtain ⟨owed, free⟩ := ih live
    by_cases eq : b = a
    · simp [eq, Owes, take_consumes] at owed
    · exact ⟨by simpa [Owes, read_write_other _ _ eq] using owed,
        fun mem => free (List.mem_filter.mpr ⟨mem, by simp [Ne.symm eq]⟩)⟩
  | inner _ _ ih =>
    intro live
    obtain ⟨⟨c, read, lin⟩, free⟩ := ih live
    exact ⟨⟨c, read_rewind_inv read, lin⟩, free⟩
  | @store _ _ _ _ _ grow _ _ _ read st _ ih =>
    intro live
    obtain ⟨owed, free⟩ := ih live
    exact ⟨no_new_obligations (effects_project (.write (grow := grow) read st)) a owed, free⟩

theorem balance_edges {reported : Bool} {m : Watermark} {sites : List WriteSite} {h out : Heap}
    {pending : List Address} (run : CutTrace m sites reported h pending out)
    (clear : sites.any (WriteSite.observe m.region) = false) (old : OldEdges m h) :
    OldEdges m out := by
  induction run with
  | done | unspent => exact old
  | alloc floor _ ih | linear floor _ ih => exact ih (append_preserves_edges _ old floor)
  | take _ _ ih => exact ih (consume_preserves_edges _ old)
  | inner _ _ ih =>
    exact ih (fun a c keep read => old a c keep (read_rewind_inv read))
  | @store site _ _ _ _ grow _ _ mem read st _ ih =>
    have quiet : site.observe m.region = false := by
      apply Bool.eq_false_iff.mpr
      intro fired
      exact Bool.false_ne_true (clear.symm.trans (List.any_eq_true.mpr ⟨site, mem, fired⟩))
    have exec := effects_project (Happens.write (grow := grow) read st)
    apply ih
    exact write_scan_sound exec ((observe_eq _ _).symm.trans quiet) old

-- Bindings are simultaneous, but do not constrain the order of
-- successful takes in the heap trace.
inductive SourceMatches (later : SuffixReads) :
    List SourceStep → Values → Context → Prop where
  | done {env : Values} {ctx : Context} :
      Reads env (scopedReads later) ctx.result → Reads env (scopedReads later) ctx.locals →
      Reads env (scopedReads later) ctx.outputs → Reads env (scopedReads later) ctx.handlers →
      SourceMatches later [] env ctx
  | next {s : SourceStep} :
      Matched env s.pattern s.rhs fields →
      SourceMatches later rest (putFields fields env) ctx →
      SourceMatches later (s :: rest) env ctx

def sourcePlan (name cap : Nat) (later : SuffixReads) (body : List SourceStep) : CutPlan :=
  ((sourceBlock name later body).block.lower cap).block.plan

theorem source_writes (name cap : Nat) (later : SuffixReads) (body : List SourceStep) :
    ((sourceBlock name later body).writes.any (WriteSite.observe cap)) =
      (sourcePlan name cap later body).effects.mayWrite := by
  induction body with
  | nil => rfl
  | cons s rest ih =>
    simp only [sourcePlan, sourceBlock, Lexical.writes, Lexical.block, CheckedBlock.lower,
      Flow.block, CutBlock.plan, List.any_append, sites_observe_eq, Mutation.mayWrite,
      observe_eq] at ih ⊢
    rw [ih]

theorem source_roots {m : Watermark} {later : SuffixReads} {body : List SourceStep}
    {env : Values} {ctx : Context} {y : Young}
    (matchesBody : SourceMatches later body env ctx) (tracks : Tracks m env y) (name : Nat) :
    let plan := sourcePlan name m.region later body
    plan.roots.may (scanCut y plan.lets) = false → ∀ a ∈ ctx.roots, Retained m a := by
  induction matchesBody generalizing y with
  | done r l o h =>
    exact (typed_roots tracks (TypedRun.rewind (heap := fun _ => []) r l o h)).2
  | next matched _ ih =>
    have step := ih (matched_components_safe tracks matched)
    simpa only [sourcePlan, sourceBlock, Lexical.block, CheckedBlock.lower, Flow.block,
      CutBlock.plan, CutPlan.roots, scanCut, classified_types] using step

theorem balanced_covers {m : Watermark} {name : Nat} {later : SuffixReads}
    {body : List SourceStep} {env : Values} {h after : Heap} {ctx : Context}
    (start : AtCheckpoint m env h) (bindings : SourceMatches later body env ctx)
    (trace : Balanced m (sourceBlock name later body).writes h [] after) :
    Covers (compileCut (sourcePlan name m.region later body)) m ctx after := by
  apply cover_from_parts start
  · rw [← source_writes]
    exact balance_edges trace
  · exact fun a live => (balance_live trace a live).1
  · exact source_roots bindings
      (fun n _ a mem => before_floor start (start.locals n a mem)) name

theorem balanced_rewind_safe {name : Nat} {prior body : List SourceStep} {first : SourceStep}
    {later : SuffixReads} {m : Watermark} {env : Values} {h after : Heap} {ctx : Context}
    {rust stage : Bool} (opened : first.opens name = some m.region)
    (kept : ∀ s ∈ body, s.keeps name) (start : AtCheckpoint m env h)
    (bindings : SourceMatches later body env ctx)
    (trace : Balanced m (sourceBlock name later body).writes h [] after)
    (result : sourceVerdicts name (prior ++ first :: body) later = some (rust, stage))
    (ok : rust || stage) :
    (∀ a, Reachable ctx after a → Retained m a ∧ Reachable ctx (rewind after m) a ∧
        readCell (rewind after m) a = readCell after a) ∧
    (∀ a c, readCell after a = some c → c.linear = true →
        readCell (rewind after m) a = some c) := by
  have eq := source_agreement _ _ _ result
  have accepted : rust = true := by simpa [← eq] using ok
  simp only [sourceVerdicts, resolve_direct prior opened kept, Option.map_some, Option.some.injEq,
    Prod.mk.injEq, visit_eq, Bool.not_false, Bool.true_and] at result
  have checked := result.1.trans accepted
  rw [checked_scan_eq, flow_scan_eq, accepts_iff_checkCut] at checked
  have safe := checkCut_sound (balanced_covers start bindings trace) checked
  exact ⟨fun _ live => rewind_safety safe live,
    fun _ _ read linear => rewind_preserves_linear safe read linear⟩

theorem balanced_reachable_covered {m : Watermark} {name : Nat} {later : SuffixReads}
    {body : List SourceStep} {env : Values} {h after : Heap} {ctx : Context} {a : Address}
    (start : AtCheckpoint m env h) (bindings : SourceMatches later body env ctx)
    (trace : Balanced m (sourceBlock name later body).writes h [] after)
    (live : Reachable ctx after a) :
    (compileCut (sourcePlan name m.region later body)).contains (age m a) :=
  summary_reaches (balanced_covers start bindings trace) live

-- The audit exports one tree, with types on uses and operation operands.
-- A call keeps argument order, its receiver and the distinction between
-- a named function and a local function value. Compute the write sites
-- here, before either visitor examines the checkpoint interval.
inductive Target where
  | globalFn
  | localFn (signature : CapShape)
  | method (object : CapShape) (storesLast : Bool)
  | indirect (signature : CapShape)

def Target.receiver : Target → Receiver
  | .globalFn | .localFn _ => .named
  | .method obj _ => .method obj
  | .indirect _ => .indirect

def Target.stores : Target → Bool
  | .method _ last => last
  | _ => false

abbrev Actual := CapShape × Bool

def Target.arguments (target : Target) : List Actual → List WriteSite
  | [] => []
  | (t, mutArg) :: rest =>
    .argument target.receiver t mutArg (target.stores && rest.isEmpty) :: target.arguments rest

inductive SourceOp where
  | assign (rhs : CapShape)
  | handler (initial : CapShape)
  | closure (signature : CapShape)
  | call (target : Target) (args : List Actual)

def SourceOp.sites (children : TypedUses) : SourceOp → List WriteSite
  | .assign rhs => [.assign rhs]
  | .handler init => [.handler init]
  | .closure sig => [closureSite sig children]
  | .call target args =>
    let sites := target.arguments args
    match target with
    | .localFn t | .indirect t => .invoke t :: sites
    | _ => sites

abbrev Location := Nat × Nat

inductive ScopedExpr where
  | empty
  | name (n : Nat) (ty : CapShape)
  | both (p q : ScopedExpr)
  | scope (names : List Nat) (body : ScopedExpr)
  | choice (p q : ScopedExpr)
  | loop (body : ScopedExpr)
  | node (loc : Location) (op : SourceOp) (children : ScopedExpr)

def ScopedExpr.reads : ScopedExpr → TypedUses
  | .empty => .empty
  | .name n t => .name n t
  | .both p q => .both p.reads q.reads
  | .scope ns p => .scope ns p.reads
  | .choice p q => .choice p.reads q.reads
  | .loop p => .loop p.reads
  | .node _ _ children => children.reads

def writesAt : List WriteSite → EffectsTree
  | [] => .pure
  | s :: rest => .seq (.write s) (writesAt rest)

def ScopedExpr.effects : ScopedExpr → EffectsTree
  | .empty | .name .. => .pure
  | .both p q => .seq p.effects q.effects
  | .scope _ p => p.effects
  | .choice p q => .branch p.effects q.effects
  | .loop p => .loop p.effects
  | .node _ op children => .seq (writesAt (op.sites children.reads)) children.effects

-- The diagnostic visitor records one location per operation, even
-- when several arguments can publish the same handle.
def ScopedExpr.locations (cap : Nat) : ScopedExpr → List Location
  | .empty | .name .. => []
  | .both p q | .choice p q => p.locations cap ++ q.locations cap
  | .scope _ p | .loop p => p.locations cap
  | .node loc op children =>
    let below := children.locations cap
    if (op.sites children.reads).any (WriteSite.observe cap) then loc :: below else below

theorem writesAt_sites (sites : List WriteSite) : (writesAt sites).sites = sites := by
  induction sites <;> simp_all [writesAt, EffectsTree.sites]

theorem locations_agree (expr : ScopedExpr) (cap : Nat) :
    (expr.locations cap).isEmpty = !expr.effects.observe cap := by
  have emptyAppend (p q : List Location) : (p ++ q).isEmpty = (p.isEmpty && q.isEmpty) := by
    cases p <;> rfl
  induction expr with
  | node loc op children ih =>
    simp only [ScopedExpr.locations, ScopedExpr.effects, EffectsTree.observe]
    rw [← sites_observe_eq (writesAt _) cap, writesAt_sites]
    cases (op.sites children.reads).any (WriteSite.observe cap) <;> simp [ih]
  | _ => simp_all [ScopedExpr.locations, ScopedExpr.effects, EffectsTree.observe]

-- Select an actual by its position at runtime. Only a final argument
-- can be stored by set or insert. An earlier argument can still be
-- published through an inout, a branded receiver or a mutable payload.
theorem argument_at (target : Target) (before after : List Actual) (ty : CapShape) (mode : Bool) :
    WriteSite.argument target.receiver ty mode (target.stores && after.isEmpty) ∈
      target.arguments (before ++ (ty, mode) :: after) := by
  induction before with
  | nil => exact List.mem_cons_self
  | cons a _ ih =>
    obtain ⟨_, _⟩ := a
    exact List.mem_cons_of_mem _ ih

theorem argument_in_call {target : Target} {site : WriteSite} {args : List Actual}
    (read : TypedUses) (mem : site ∈ target.arguments args) :
    site ∈ SourceOp.sites read (.call target args) := by
  cases target with
  | globalFn | method => exact mem
  | localFn | indirect => exact List.mem_cons_of_mem _ mem

-- The runtime rules do not inspect the visitor's list of writes.
inductive Publication (cap : Nat) (u : TypedUses) : SourceOp → List Address → Prop where
  | assign : Holds t xs → Publication cap u (.assign t) xs
  | handler : Holds t xs → Publication cap u (.handler t) xs
  | capture : cap ∉ sig.labels → Holds (captureShape (u.walk []) u.nodes) xs →
      Publication cap u (.closure sig) xs
  | localFn : Channel t xs → Publication cap u (.call (.localFn t) args) xs
  | indirect : Channel t xs → Publication cap u (.call (.indirect t) args) xs
  | output : Holds t xs →
      Publication cap u (.call target (prior ++ (t, true) :: rest)) xs
  | store : Holds t xs →
      Publication cap u (.call (.method obj true) (prior ++ [(t, mode)])) xs
  | receiver : Holds obj xs → Holds t xs →
      Publication cap u (.call (.method obj b) (prior ++ (t, mode) :: rest)) xs
  | direct : Channel t xs →
      Publication cap u (.call .globalFn (prior ++ (t, mode) :: rest)) xs
  | localArg : Channel t xs →
      Publication cap u (.call (.localFn sig) (prior ++ (t, mode) :: rest)) xs

theorem publication_site {cap : Nat} {u : TypedUses} {op : SourceOp} {xs : List Address}
    (pub : Publication cap u op xs) :
    ∃ site ∈ op.sites u, Stores cap site xs := by
  cases pub with
  | assign h => exact ⟨_, List.mem_cons_self, .assign h⟩
  | handler h => exact ⟨_, List.mem_cons_self, .handler h⟩
  | capture hidden h => exact ⟨_, List.mem_cons_self, .capture hidden h⟩
  | localFn ch | indirect ch => exact ⟨_, List.mem_cons_self, .invoke ch⟩
  | output h => exact ⟨_, argument_in_call u (argument_at _ _ _ _ _), .inoutArg h⟩
  | store h => exact ⟨_, argument_in_call u (argument_at _ _ [] _ _), .stored h⟩
  | receiver obj h => exact ⟨_, argument_in_call u (argument_at _ _ _ _ _), .receiver obj h⟩
  | direct ch | localArg ch => exact ⟨_, argument_in_call u (argument_at _ _ _ _ _), .direct ch⟩

-- At rewind Rust visits the visible environment and tests for a move
-- at the empty path. Stage 2 walks the binding table, keeping the most
-- recent binding of each name. A field move cannot clear the entire row.
-- Each storage node records the payload mode in the enclosing bounds.
inductive OwnerShape where
  | empty
  | storage (region : Nat) (linear : Bool) (payload : OwnerShape)
  | pair (left right : OwnerShape)

def OwnerShape.linearAt (region : Nat) : OwnerShape → Bool
  | .empty => false
  | .storage r linear payload => (region == r && linear) || payload.linearAt region
  | .pair left right => left.linearAt region || right.linearAt region

inductive LinearOwner (a : Address) : OwnerShape → Prop where
  | cell : LinearOwner a (.storage a.region true payload)
  | nested : LinearOwner a payload → LinearOwner a (.storage r linear payload)
  | left : LinearOwner a x → LinearOwner a (.pair x y)
  | right : LinearOwner a y → LinearOwner a (.pair x y)

theorem owner_detected {a : Address} {ty : OwnerShape} (owns : LinearOwner a ty) :
    ty.linearAt a.region = true := by
  induction owns <;> simp_all [OwnerShape.linearAt]

structure OwnerRow where
  name : Nat
  ty : OwnerShape
  moved : List (List Nat)

-- Innermost first. A moved inner binding still shadows the earlier one.
def visibleOwners : List OwnerRow → List OwnerRow
  | [] => []
  | b :: bs => b :: (visibleOwners bs).filter (fun x => x.name != b.name)

def OwnerRow.live (cap : Nat) (b : OwnerRow) : Bool :=
  !b.moved.any List.isEmpty && b.ty.linearAt cap

def stageLive (cap : Nat) (seen : List Nat) : List OwnerRow → Bool
  | [] => false
  | b :: bs => (!seen.contains b.name && b.live cap) || stageLive cap (b.name :: seen) bs

theorem stage_live_iff (cap : Nat) (bs : List OwnerRow) (seen : List Nat) :
    stageLive cap seen bs = true ↔
      ∃ b ∈ visibleOwners bs, b.name ∉ seen ∧ b.live cap = true := by
  induction bs generalizing seen with
  | nil => simp [stageLive, visibleOwners]
  | cons b bs ih =>
    simp [stageLive, ih, visibleOwners]
    grind

theorem owners_agree (cap : Nat) (bs : List OwnerRow) :
    (visibleOwners bs).any (OwnerRow.live cap) = stageLive cap [] bs := by
  apply Bool.eq_iff_iff.mpr
  simp [List.any_eq_true, stage_live_iff]

def ownersClear (cap : Nat) (bs : List OwnerRow) : Prop :=
  (visibleOwners bs).any (OwnerRow.live cap) = false ∨ stageLive cap [] bs = false

-- Ownership typing relates each unconsumed address to a visible binding.
-- The relation permits pending cells, including cells inside aggregates.
def OwnedBy (pending : List Address) (bs : List OwnerRow) : Prop :=
  ∀ a ∈ pending, ∃ b ∈ visibleOwners bs, [] ∉ b.moved ∧ LinearOwner a b.ty

def PendingIn (cap : Nat) (pending : List Address) : Prop :=
  ∀ a ∈ pending, a.region = cap

theorem owners_exhausted {cap : Nat} {pending : List Address} {bs : List OwnerRow}
    (brand : PendingIn cap pending) (owned : OwnedBy pending bs) (ok : ownersClear cap bs) :
    pending = [] := by
  cases pending with
  | nil => rfl
  | cons a rest =>
    have mem : a ∈ a :: rest := List.mem_cons_self
    obtain ⟨b, visible, unmoved, owns⟩ := owned a mem
    have live : b.live cap = true := by
      have openPath : b.moved.any List.isEmpty = false := by
        simp [List.any_eq_false]
        exact fun x mem eq => unmoved (eq ▸ mem)
      simp [OwnerRow.live, openPath, ← brand a mem, owner_detected owns]
    have found := List.any_eq_true.mpr ⟨b, visible, live⟩
    simp [ownersClear, ← owners_agree, found] at ok

-- Track the addresses allocated since this mark. A value present at
-- entry can have any type, but cannot contain one of these allocations.
-- Taking an outer cell returns its contents, including any inner owners.
inductive OwnerValue where
  | prior (ty : OwnerShape)
  | cell (a : Address) (payload : OwnerValue)
  | pair (left right : OwnerValue)

def OwnerValue.shape : OwnerValue → OwnerShape
  | .prior ty => ty
  | .cell a x => .storage a.region true x.shape
  | .pair x y => .pair x.shape y.shape

def OwnerValue.cells : OwnerValue → List Address
  | .prior _ => []
  | .cell a x => a :: x.cells
  | .pair x y => x.cells ++ y.cells

theorem cell_has_owner {a : Address} {v : OwnerValue} (mem : a ∈ v.cells) :
    LinearOwner a v.shape := by
  induction v with
  | prior => simp [OwnerValue.cells] at mem
  | cell b v ih =>
    rcases List.mem_cons.mp mem with rfl | nested
    · exact .cell
    · exact .nested (ih nested)
  | pair x y left right =>
    rcases List.mem_append.mp mem with fst | snd
    · exact .left (left fst)
    · exact .right (right snd)

structure OwnerLocal where
  name : Nat
  value : OwnerValue
  moved : List (List Nat)

def OwnerLocal.row (b : OwnerLocal) : OwnerRow := ⟨b.name, b.value.shape, b.moved⟩

-- Looking up a moved binding still ends the search. Only a whole
-- transfer clears a linear owner (projecting out a field is E0306).
def heldAt (n : Nat) (a : Address) : List OwnerLocal → Prop
  | [] => False
  | b :: bs => if n = b.name then [] ∉ b.moved ∧ a ∈ b.value.cells else heldAt n a bs

theorem held_visible {n : Nat} {a : Address} {bs : List OwnerLocal} (h : heldAt n a bs) :
    ∃ b ∈ visibleOwners (bs.map OwnerLocal.row),
      n = b.name ∧ [] ∉ b.moved ∧ LinearOwner a b.ty := by
  induction bs with
  | nil => contradiction
  | cons b bs ih =>
    simp only [heldAt] at h
    split at h
    · exact ⟨b.row, List.mem_cons_self, by assumption, h.1, cell_has_owner h.2⟩
    · obtain ⟨x, mem, eq, live⟩ := ih h
      exact ⟨x, List.mem_cons_of_mem _ (List.mem_filter.mpr ⟨mem,
        bne_iff_ne.mpr (eq ▸ by assumption : x.name ≠ b.name)⟩), eq, live⟩

-- Exhaustion and shadow checks depend only on the type and move paths.
def OwnerShape.hasLinear : OwnerShape → Bool
  | .empty => false
  | .storage _ linear v => linear || v.hasLinear
  | .pair x y => x.hasLinear || y.hasLinear

theorem linear_shape {a : Address} {ty : OwnerShape} (h : LinearOwner a ty) :
    ty.hasLinear = true := by
  induction h <;> simp_all [OwnerShape.hasLinear]

def OwnerRow.spent (b : OwnerRow) : Bool := b.moved.any List.isEmpty || !b.ty.hasLinear

def canBind (n : Nat) : List OwnerRow → Bool
  | [] => true
  | b :: bs => if n = b.name then b.spent else canBind n bs

theorem spent_clear {b : OwnerLocal} {a : Address} (spent : b.row.spent = true)
    (live : [] ∉ b.moved) (mem : a ∈ b.value.cells) : False := by
  have openPath : b.moved.any List.isEmpty = false := by
    simp [List.any_eq_false]
    exact fun x h eq => live (eq ▸ h)
  simp [OwnerRow.spent, OwnerLocal.row, openPath, linear_shape (cell_has_owner mem)] at spent

theorem shadow_clear {bs : List OwnerLocal} {n : Nat} {a : Address}
    (ok : canBind n (bs.map OwnerLocal.row) = true) (h : heldAt n a bs) : False := by
  induction bs with
  | nil => contradiction
  | cons b bs ih =>
    simp only [heldAt] at h
    simp only [List.map, canBind] at ok
    by_cases eq : n = b.name
    · rw [ite_eq_left eq] at h
      rw [ite_eq_left (show n = b.row.name from eq)] at ok
      exact spent_clear ok h.1 h.2
    · rw [ite_eq_right eq] at h
      rw [ite_eq_right (show n ≠ b.row.name from eq)] at ok
      exact ih ok h

inductive Exchange : List OwnerLocal → List OwnerLocal → Prop where
  | swap {b c : OwnerLocal} : b.name ≠ c.name → Exchange (b :: c :: bs) (c :: b :: bs)
  | beneath : Exchange bs cs → Exchange (b :: bs) (b :: cs)

theorem exchange_held {bs cs : List OwnerLocal} {n : Nat} {a : Address}
    (step : Exchange bs cs) (h : heldAt n a bs) : heldAt n a cs := by
  induction step with
  | swap ne => simp only [heldAt] at h ⊢; grind
  | beneath _ ih => simp only [heldAt] at h ⊢; split <;> grind

structure OwnerState where
  pending : List Address
  locals : List OwnerLocal
  stack : List OwnerValue

def OwnerState.keeps (s : OwnerState) (a : Address) : Prop :=
  a ∈ s.stack.flatMap OwnerValue.cells ∨ ∃ n, heldAt n a s.locals

def OwnerState.tracked (s : OwnerState) : Prop :=
  ∀ a ∈ s.pending, s.keeps a

-- The temporary stack models transfer during an expression, including
-- simultaneous tuple patterns. Exchange brings a visible name to the
-- front without ever moving it past a more recent namesake.
inductive Transfer : OwnerState → OwnerState → Prop where
  | push : Transfer ⟨p, bs, vs⟩ ⟨p, bs, .prior ty :: vs⟩
  | drop : Transfer ⟨p, bs, .prior ty :: vs⟩ ⟨p, bs, vs⟩
  | pair : Transfer ⟨p, bs, x :: y :: vs⟩ ⟨p, bs, .pair x y :: vs⟩
  | split : Transfer ⟨p, bs, .pair x y :: vs⟩ ⟨p, bs, x :: y :: vs⟩
  | bind : canBind n (bs.map OwnerLocal.row) = true →
      Transfer ⟨p, bs, v :: vs⟩ ⟨p, ⟨n, v, []⟩ :: bs, vs⟩
  | move : Transfer ⟨p, ⟨n, v, []⟩ :: bs, vs⟩ ⟨p, ⟨n, v, [[]]⟩ :: bs, v :: vs⟩
  | leave {b : OwnerLocal} : b.row.spent = true →
      Transfer ⟨p, b :: bs, vs⟩ ⟨p, bs, vs⟩
  | exchange : Exchange bs cs → Transfer ⟨p, bs, vs⟩ ⟨p, cs, vs⟩

theorem transfer_pending {s t : OwnerState} (step : Transfer s t) :
    t.pending = s.pending := by cases step <;> rfl

theorem transfer_keeps {s t : OwnerState} {a : Address}
    (step : Transfer s t) (h : s.keeps a) : t.keeps a := by
  cases step with
  | push | drop | pair | split =>
    simpa [OwnerState.keeps, OwnerValue.cells, List.append_assoc] using h
  | @bind n bs p v vs free =>
    rcases h with mem | ⟨k, held⟩
    · rcases List.mem_append.mp mem with top | rest
      · exact .inr ⟨n, by simp [heldAt, top]⟩
      · exact .inl rest
    · have ne : k ≠ n := fun eq => shadow_clear (a := a) free (eq ▸ held)
      exact .inr ⟨k, by simpa [heldAt, ne] using held⟩
  | @move p n v bs vs =>
    rcases h with mem | ⟨k, held⟩
    · exact .inl (List.mem_append_right _ mem)
    · by_cases eq : k = n
      · exact .inl (List.mem_append_left _ (by simpa [heldAt, eq] using held))
      · exact .inr ⟨k, by simpa [heldAt, eq] using held⟩
  | @leave p bs vs b spent =>
    rcases h with mem | ⟨k, held⟩
    · exact .inl mem
    · by_cases eq : k = b.name
      · simp only [heldAt, ite_eq_left eq] at held
        exact (spent_clear spent held.1 held.2).elim
      · exact .inr ⟨k, by simpa [heldAt, eq] using held⟩
  | exchange swap =>
    rcases h with mem | ⟨k, held⟩
    · exact .inl mem
    · exact .inr ⟨k, exchange_held swap held⟩

theorem transfer_tracked {s t : OwnerState} (step : Transfer s t)
    (inv : s.tracked) : t.tracked := by
  intro a mem
  rw [transfer_pending step] at mem
  exact transfer_keeps step (inv a mem)

theorem alloc_tracked {p : List Address} {bs : List OwnerLocal} {v : OwnerValue}
    {vs : List OwnerValue} (a : Address) (inv : OwnerState.tracked ⟨p, bs, v :: vs⟩) :
    OwnerState.tracked ⟨a :: p, bs, .cell a v :: vs⟩ := by
  intro b mem
  rcases List.mem_cons.mp mem with rfl | other
  · exact .inl (List.mem_cons_self)
  · rcases inv b other with stack | localName
    · exact .inl (List.mem_cons_of_mem _ stack)
    · exact .inr localName

theorem take_tracked {p : List Address} {bs : List OwnerLocal} {v : OwnerValue}
    {vs : List OwnerValue} {a : Address}
    (inv : OwnerState.tracked ⟨p, bs, .cell a v :: vs⟩) :
    OwnerState.tracked ⟨p.filter (· != a), bs, v :: vs⟩ := by
  intro b mem
  obtain ⟨mem, ne⟩ := List.mem_filter.mp mem
  rcases inv b mem with stack | localName
  · exact .inl ((List.mem_cons.mp stack).resolve_left (bne_iff_ne.mp ne))
  · exact .inr localName

theorem at_boundary {p : List Address} {bs : List OwnerLocal}
    (inv : OwnerState.tracked ⟨p, bs, []⟩) : OwnedBy p (bs.map OwnerLocal.row) := by
  intro a mem
  rcases inv a mem with stack | ⟨n, held⟩
  · contradiction
  · obtain ⟨b, visible, _, live⟩ := held_visible held
    exact ⟨b, visible, live⟩

-- A publication is local to an operation. The enclosing statement need
-- not provide a list of possible writes, or a proof that its own visitor
-- saw every executed operation. Branches may choose either arm, loops
-- may execute arbitrarily often, and the pending addresses thread
-- through expressions and into subsequent statements.
inductive Performs (m : Watermark) :
    ScopedExpr → Heap → OwnerState → Heap → OwnerState → Prop where
  | skip : Performs m e h p h p
  | seq : Performs m l h p mid q → Performs m r mid q last t →
      Performs m (.both l r) h p last t
  | left : Performs m l h p last t → Performs m (.choice l r) h p last t
  | right : Performs m r h p last t → Performs m (.choice l r) h p last t
  | scope : Performs m body h p last t → Performs m (.scope ns body) h p last t
  | repeatBody : Performs m body h p mid q → Performs m (.loop body) mid q last t →
      Performs m (.loop body) h p last t
  | children : Performs m body h p last t → Performs m (.node loc op body) h p last t
  | store {op : SourceOp} {body : ScopedExpr} :
      Performs m (.node loc op body) h p mid q →
      readCell mid a = some c → Publication m.region body.reads op xs →
      Performs m (.node loc op body) h p (publish mid a c grow xs) q
  | alloc : Performs m e h p mid q → m.floor ≤ (mid m.region).length →
      Performs m e h p (appendCell mid m.region ⟨xs, false⟩) q
  | transfer : Performs m e h p mid q → Transfer q t → Performs m e h p mid t
  | linear : Performs m e h p mid ⟨q, bs, v :: vs⟩ → m.floor ≤ (mid m.region).length →
      Performs m e h p (appendCell mid m.region ⟨xs, true⟩)
        ⟨tip mid m :: q, bs, .cell (tip mid m) v :: vs⟩
  | take : Performs m e h p mid ⟨q, bs, .cell a v :: vs⟩ → readCell mid a = some c →
      Performs m e h p (writeCell mid a none) ⟨q.filter (· != a), bs, v :: vs⟩
  | untrackedTake : Performs m e h p mid q → readCell mid a = some c →
      (c.linear = false ∨ Retained m a) →
      Performs m e h p (writeCell mid a none) { q with pending := q.pending.filter (· != a) }
  | inner : Performs m e h p mid q → (∀ a ∈ q.pending, Retained inner a) →
      Performs m e h p (rewind mid inner) q

theorem performs_prepend {reported : Bool} {m : Watermark} {e : ScopedExpr} {sites : List WriteSite}
    {h mid last : Heap} {p q : OwnerState}
    (run : Performs m e h p mid q) (sub : e.effects.sites ⊆ sites)
    (rest : CutTrace m sites reported mid q.pending last) : CutTrace m sites reported h p.pending last := by
  induction run with
  | skip => exact rest
  | seq _ _ ih₁ ih₂ =>
    exact ih₁ (fun _ mem => sub (List.mem_append_left _ mem))
      (ih₂ (fun _ mem => sub (List.mem_append_right _ mem)) rest)
  | left _ ih => exact ih (fun _ mem => sub (List.mem_append_left _ mem)) rest
  | right _ ih | children _ ih =>
    exact ih (fun _ mem => sub (List.mem_append_right _ mem)) rest
  | scope _ ih => exact ih sub rest
  | repeatBody _ _ ih₁ ih₂ => exact ih₁ sub (ih₂ sub rest)
  | store _ read pub ih =>
    obtain ⟨site, mem, st⟩ := publication_site pub
    apply ih sub
    apply CutTrace.store _ read st rest
    apply sub
    simp only [ScopedExpr.effects, EffectsTree.sites, writesAt_sites]
    exact List.mem_append_left _ mem
  | alloc _ floor ih => exact ih sub (.alloc floor rest)
  | transfer _ step ih => exact ih sub (by rwa [transfer_pending step] at rest)
  | linear _ floor ih => exact ih sub (.linear floor rest)
  | take _ read ih | untrackedTake _ read _ ih => exact ih sub (.take read rest)
  | inner _ keep ih => exact ih sub (.inner keep rest)

theorem performs_region {m : Watermark} {e : ScopedExpr} {h mid : Heap} {p q : OwnerState}
    (run : Performs m e h p mid q) (brand : PendingIn m.region p.pending) :
    PendingIn m.region q.pending := by
  induction run with
  | skip => exact brand
  | seq _ _ ih₁ ih₂ | repeatBody _ _ ih₁ ih₂ => exact ih₂ (ih₁ brand)
  | left _ ih | right _ ih | scope _ ih | children _ ih | store _ _ _ ih
    | alloc _ _ ih | inner _ _ ih => exact ih brand
  | transfer _ step ih => rw [transfer_pending step]; exact ih brand
  | linear _ _ ih =>
    intro a mem
    rcases List.mem_cons.mp mem with rfl | other
    · rfl
    · exact ih brand a other
  | take _ _ ih | untrackedTake _ _ _ ih => exact fun a mem => ih brand a (List.mem_filter.mp mem).1

theorem performs_tracked {m : Watermark} {e : ScopedExpr} {h mid : Heap} {p q : OwnerState}
    (run : Performs m e h p mid q) (inv : p.tracked) : q.tracked := by
  induction run with
  | skip => exact inv
  | seq _ _ ih₁ ih₂ | repeatBody _ _ ih₁ ih₂ => exact ih₂ (ih₁ inv)
  | left _ ih | right _ ih | scope _ ih | children _ ih | store _ _ _ ih
    | alloc _ _ ih | inner _ _ ih => exact ih inv
  | transfer _ step ih => exact transfer_tracked step (ih inv)
  | linear _ _ ih => exact alloc_tracked _ (ih inv)
  | take _ _ ih => exact take_tracked (ih inv)
  | untrackedTake _ _ _ ih => exact fun a mem => ih inv a (List.mem_filter.mp mem).1

-- Statement boundaries have no outstanding temporary. At the cut
-- erase the final local values to the rows examined by the checker.
inductive ScopedRun (m : Watermark) (later : SuffixReads) :
    List OwnerRow → List SourceStep → Values → Heap → OwnerState → Context → Heap → Prop where
  | done {env : Values} {ctx : Context} :
      Reads env (scopedReads later) ctx.result → Reads env (scopedReads later) ctx.locals →
      Reads env (scopedReads later) ctx.outputs → Reads env (scopedReads later) ctx.handlers →
      ScopedRun m later (bs.map OwnerLocal.row) [] env h ⟨pending, bs, []⟩ ctx h
  | next {s : SourceStep} {e : ScopedExpr} :
      s.tree = e.effects → Performs m e h ⟨p, before, []⟩ mid ⟨q, following, []⟩ →
      Matched env s.pattern s.rhs fields →
      ScopedRun m later owners rest (putFields fields env) mid ⟨q, following, []⟩ ctx last →
      ScopedRun m later owners (s :: rest) env h ⟨p, before, []⟩ ctx last

theorem scoped_history {m : Watermark} {later : SuffixReads} {owners : List OwnerRow} {body : List SourceStep}
    {env : Values} {h after : Heap} {state : OwnerState} {ctx : Context}
    (run : ScopedRun m later owners body env h state ctx after)
    (brand : PendingIn m.region state.pending) (inv : state.tracked)
    (name : Nat) :
    SourceMatches later body env ctx ∧ ∀ sites, (sourceBlock name later body).writes ⊆ sites →
      CutTrace m sites (stageLive m.region [] owners) h state.pending after := by
  induction run with
  | done r l o s =>
    refine ⟨.done r l o s, fun _ _ => ?_⟩
    cases found : stageLive m.region [] _ with
    | true => exact .unspent rfl
    | false =>
      cases owners_exhausted brand (at_boundary inv) (.inr found)
      exact .done
  | next eq act matched _ ih =>
    have ih := ih (performs_region act brand) (performs_tracked act inv)
    refine ⟨.next matched ih.1, fun sites sub => ?_⟩
    simp only [sourceBlock, Lexical.writes, eq] at sub
    exact performs_prepend act (fun _ mem => sub (List.mem_append_left _ mem))
      (ih.2 sites (fun _ mem => sub (List.mem_append_right _ mem)))

theorem scoped_trace {m : Watermark} {later : SuffixReads} {owners : List OwnerRow} {body : List SourceStep}
    {env : Values} {h after : Heap} {state : OwnerState} {ctx : Context}
    (run : ScopedRun m later owners body env h state ctx after)
    (brand : PendingIn m.region state.pending) (inv : state.tracked)
    (clear : ownersClear m.region owners) (name : Nat) :
    SourceMatches later body env ctx ∧ ∀ sites, (sourceBlock name later body).writes ⊆ sites →
      Balanced m sites h state.pending after := by
  have trace := scoped_history run brand inv name
  have noOwner : stageLive m.region [] owners = false := by
    simpa [ownersClear, owners_agree] using clear
  rwa [noOwner] at trace

theorem scoped_covers {m : Watermark} {later : SuffixReads} {owners : List OwnerRow} {body : List SourceStep}
    {env : Values} {h after : Heap} {ctx : Context}
    (clear : ownersClear m.region owners) (start : AtCheckpoint m env h)
    {initial : List OwnerLocal}
    (run : ScopedRun m later owners body env h ⟨[], initial, []⟩ ctx after) (name : Nat) :
    Covers (compileCut (sourcePlan name m.region later body)) m ctx after := by
  obtain ⟨matchesBody, trace⟩ := scoped_trace run (by simp [PendingIn]) (by simp [OwnerState.tracked]) clear name
  exact balanced_covers start matchesBody (trace _ (fun _ mem => mem))

-- Even a rejected rewind has a complete approximation. In particular
-- E0795 need not be ruled out to obtain coverage of the graph.
theorem scoped_all_covers {m : Watermark} {later : SuffixReads} {owners : List OwnerRow}
    {body : List SourceStep} {env : Values} {h after : Heap} {ctx : Context}
    (start : AtCheckpoint m env h) {initial : List OwnerLocal}
    (run : ScopedRun m later owners body env h ⟨[], initial, []⟩ ctx after) (name : Nat) :
    Covers ((compileCut (sourcePlan name m.region later body)).withOwners
      (stageLive m.region [] owners)) m ctx after := by
  obtain ⟨bindings, history⟩ := scoped_history run (by simp [PendingIn]) (by simp [OwnerState.tracked]) name
  have trace := history _ (fun _ mem => mem)
  apply cover_with_owners start
  · rw [← source_writes]
    exact balance_edges trace
  · intro clear a live
    rw [clear] at trace
    exact (balance_live trace a live).1
  · exact source_roots bindings
      (fun n _ a mem => before_floor start (start.locals n a mem)) name

theorem scoped_reachable_covered {m : Watermark} {later : SuffixReads} {owners : List OwnerRow} {body : List SourceStep}
    {env : Values} {h after : Heap} {ctx : Context} {a : Address}
    (start : AtCheckpoint m env h)
    {initial : List OwnerLocal}
    (run : ScopedRun m later owners body env h ⟨[], initial, []⟩ ctx after)
    (live : Reachable ctx after a) (name : Nat) :
    (compileCut (sourcePlan name m.region later body)).contains (age m a) := by
  have covered := summary_reaches (scoped_all_covers start run name) live
  exact covered

-- Combine the two independent decisions made at the same rewind. The
-- interval pass checks E0796, the visible linear bindings check E0795.
theorem scoped_check {name cap : Nat} {prior body : List SourceStep}
    {later : SuffixReads} (owners : List OwnerRow) {rust stage : Bool}
    (resolved : resolveMark name prior = some (cap, body))
    (result : sourceVerdicts name prior later = some (rust, stage)) :
    let answer := checkCut ((compileCut (sourcePlan name cap later body)).withOwners
      (stageLive cap [] owners))
    answer = (rust && !(visibleOwners owners).any (OwnerRow.live cap)) ∧
    answer = (stage && !stageLive cap [] owners) := by
  have eq := source_agreement _ _ _ result
  simp only [sourceVerdicts, resolved, Option.map_some, Option.some.injEq,
    Prod.mk.injEq, visit_eq, Bool.not_false, Bool.true_and] at result
  have verdict : checkCut (compileCut (sourcePlan name cap later body)) = rust := by
    apply Bool.eq_iff_iff.mpr
    rw [← result.1, checked_scan_eq, flow_scan_eq, accepts_iff_checkCut]
    rfl
  simp [withOwners_check, owners_agree, verdict, eq]

-- A single executable decision on the exported prefix, suffix and owner
-- table. Resolve the checkpoint before selecting the region in either scan.
def decideRewind (name : Nat) (prior : List SourceStep) (later : SuffixReads)
    (owners : List OwnerRow) : Option Bool :=
  (resolveMark name prior).map fun (cap, body) =>
    checkCut ((compileCut (sourcePlan name cap later body)).withOwners (stageLive cap [] owners))

theorem decision_agrees {name cap : Nat} {prior body : List SourceStep}
    {later : SuffixReads} (owners : List OwnerRow) {rust stage : Bool}
    (resolved : resolveMark name prior = some (cap, body))
    (result : sourceVerdicts name prior later = some (rust, stage)) :
    decideRewind name prior later owners =
      some (rust && !(visibleOwners owners).any (OwnerRow.live cap)) ∧
    decideRewind name prior later owners = some (stage && !stageLive cap [] owners) := by
  simp only [decideRewind, resolved, Option.map_some, Option.some.injEq]
  exact scoped_check owners resolved result

theorem decision_safe {name : Nat} {prior body : List SourceStep}
    {later : SuffixReads} {owners : List OwnerRow} {m : Watermark}
    {env : Values} {h after : Heap} {ctx : Context} {initial : List OwnerLocal}
    (resolved : resolveMark name prior = some (m.region, body)) (start : AtCheckpoint m env h)
    (run : ScopedRun m later owners body env h ⟨[], initial, []⟩ ctx after)
    (ok : decideRewind name prior later owners = some true) : CanRewind ctx after m := by
  simp only [decideRewind, resolved, Option.map_some, Option.some.injEq] at ok
  exact checkCut_sound (scoped_all_covers start run name) ok

theorem scoped_rewind_safe {name : Nat} {prior body : List SourceStep}
    {later : SuffixReads} {owners : List OwnerRow} {m : Watermark} {env : Values} {h after : Heap} {ctx : Context}
    {rust stage : Bool} (resolved : resolveMark name prior = some (m.region, body))
    (clear : ownersClear m.region owners) (start : AtCheckpoint m env h)
    {initial : List OwnerLocal}
    (run : ScopedRun m later owners body env h ⟨[], initial, []⟩ ctx after)
    (result : sourceVerdicts name prior later = some (rust, stage)) (ok : rust || stage) :
    (∀ a, Reachable ctx after a → Retained m a ∧ Reachable ctx (rewind after m) a ∧
        readCell (rewind after m) a = readCell after a) ∧
    (∀ a c, readCell after a = some c → c.linear = true →
        readCell (rewind after m) a = some c) := by
  have eq := source_agreement _ _ _ result
  have noOwner : stageLive m.region [] owners = false := by
    simpa [ownersClear, owners_agree] using clear
  have accepted : stage = true := by simpa [eq] using ok
  have checked := (decision_agrees owners resolved result).2
  rw [accepted, noOwner] at checked
  have safe := decision_safe resolved start run checked
  exact ⟨fun _ live => rewind_safety safe live,
    fun _ _ read linear => rewind_preserves_linear safe read linear⟩

/-! Compute all checkpoint columns in one pass, as in BlockFlow.
Allocated.mark indexes the append-only vector of checkpoints. Mark.after
is a position in the statement list, which also counts ordinary statements.
Closing or shadowing retires a mark without recycling its column. -/
structure BlockTable where
  height : Nat
  position : Nat
  names : List Nat
  lookup : Nat → Option Nat
  region : Nat → Nat
  after : Nat → Nat
  rows : Table

def BlockTable.empty : BlockTable :=
  ⟨0, 0, [], fun _ => none, fun _ => 0, fun _ => 0, []⟩

def BlockTable.active (t : BlockTable) : List Nat := t.names.filterMap t.lookup

def BlockTable.advance (t : BlockTable) (s : SourceStep) : BlockTable :=
  let add := s.checkpoint.toList.map Prod.fst
  let names := add ++ t.names.filter (fun n => !s.hides n && (s.opens n).isNone)
  let lookup := fun n =>
    match s.opens n with
    | some _ => some t.height
    | none => if s.hides n then none else t.lookup n
  let region := fun i => if i = t.height then (s.checkpoint.getD (0, 0)).2 else t.region i
  let after := fun i => if i = t.height then t.position + 1 else t.after i
  let rows := bindRows t.rows t.active (rowsFor t.region (components s.pattern s.rhs))
  ⟨t.height + s.checkpoint.toList.length, t.position + 1, names, lookup, region, after, rows⟩

def blockTable (prior : List SourceStep) : BlockTable :=
  prior.foldl BlockTable.advance BlockTable.empty

theorem table_last (prior : List SourceStep) (s : SourceStep) :
    blockTable (prior ++ [s]) = (blockTable prior).advance s := by
  simp [blockTable]

theorem table_height (prior : List SourceStep) :
    (blockTable prior).height = (prior.filterMap SourceStep.checkpoint).length := by
  obtain ⟨xs, rfl⟩ : ∃ xs : List SourceStep, prior = xs.reverse :=
    ⟨prior.reverse, by simp⟩
  induction xs with
  | nil => rfl
  | cons s xs ih =>
    cases h : s.checkpoint <;> simp [List.reverse_cons, table_last, BlockTable.advance, ih, h]

theorem table_position (prior : List SourceStep) :
    (blockTable prior).position = prior.length := by
  obtain ⟨xs, rfl⟩ : ∃ xs : List SourceStep, prior = xs.reverse :=
    ⟨prior.reverse, by simp⟩
  induction xs with
  | nil => rfl
  | cons s xs ih => simp [List.reverse_cons, table_last, BlockTable.advance, ih]

theorem table_index {prior : List SourceStep} {n i : Nat}
    (hit : (blockTable prior).lookup n = some i) :
    i < (blockTable prior).height ∧ n ∈ (blockTable prior).names ∧
      (blockTable prior).after i ≤ (blockTable prior).position := by
  obtain ⟨xs, rfl⟩ : ∃ xs : List SourceStep, prior = xs.reverse :=
    ⟨prior.reverse, by simp⟩
  induction xs with
  | nil => cases hit
  | cons s xs ih =>
    rw [List.reverse_cons, table_last] at hit ⊢
    cases op : s.opens n with
    | some cap =>
      simp [BlockTable.advance, op] at hit
      have mark : s.checkpoint = some (n, cap) := by
        unfold SourceStep.opens at op
        split at op
        · split at op <;> simp_all
        · contradiction
      simp [BlockTable.advance, mark, hit]
    | none =>
      cases hide : s.hides n with
      | true => simp [BlockTable.advance, op, hide] at hit
      | false =>
        simp [BlockTable.advance, op, hide] at hit
        obtain ⟨lt, mem, bound⟩ := ih hit
        refine ⟨Nat.lt_of_lt_of_le lt (Nat.le_add_right _ _),
          List.mem_append_right _ (List.mem_filter.mpr ⟨mem, by simp [hide, op]⟩), ?_⟩
        simpa [BlockTable.advance, Nat.ne_of_lt lt] using Nat.le_succ_of_le bound

theorem table_active {prior : List SourceStep} {n i : Nat}
    (hit : (blockTable prior).lookup n = some i) : i ∈ (blockTable prior).active :=
  List.mem_filterMap.mpr ⟨n, (table_index hit).2.1, hit⟩

theorem inactive_rows (rows : Table) (marks : List Nat) (bs : PatternRows) {i : Nat}
    (absent : i ∉ marks) (fresh : isYoung rows i = fun _ => false) :
    isYoung (bindRows rows marks bs) i = fun _ => false := by
  funext k
  have pending : isYoung (marks.flatMap (pendingRows rows bs)) i k = false := by
    change (marks.flatMap _).any _ = false
    rw [List.any_flatMap]
    change (marks.any fun j => isYoung (pendingRows rows bs j) i k) = false
    simp only [pending_rows_eq, List.any_eq_false]
    intro j mem
    have h : j ≠ i := fun eq => absent (eq ▸ mem)
    simp [h]
  have app (xs ys : Table) :
      isYoung (xs ++ ys) i k = (isYoung xs i k || isYoung ys i k) := by
    simp only [isYoung, List.any_append]
  rw [bindRows, app, shadow_rows_eq, pending, fresh]
  rfl

theorem table_fresh (prior : List SourceStep) {i : Nat} (bound : (blockTable prior).height ≤ i) :
    isYoung (blockTable prior).rows i = fun _ => false := by
  obtain ⟨xs, rfl⟩ : ∃ xs : List SourceStep, prior = xs.reverse :=
    ⟨prior.reverse, by simp⟩
  induction xs with
  | nil => rfl
  | cons s xs ih =>
    rw [List.reverse_cons, table_last] at bound ⊢
    have prev : (blockTable xs.reverse).height ≤ i :=
      Nat.le_trans (Nat.le_add_right _ _) bound
    apply inactive_rows
    · intro mem
      obtain ⟨_, _, hit⟩ := List.mem_filterMap.mp mem
      exact Nat.not_lt_of_ge prev (table_index hit).1
    · exact ih prev

def stepYoung (cap : Nat) (young : Young) (s : SourceStep) : Young :=
  bindCut young (bindingOrigins cap (components s.pattern s.rhs))

-- Project one live column only after every earlier opening, close,
-- assignment and simultaneous shadowing step has updated the table.
theorem table_projects {name cap : Nat} {prior body : List SourceStep}
    (found : resolveMark name prior = some (cap, body)) :
    ∃ i, (blockTable prior).lookup name = some i ∧ (blockTable prior).region i = cap ∧
      prior.drop ((blockTable prior).after i) = body ∧ isYoung (blockTable prior).rows i =
        body.foldl (stepYoung cap) (fun _ => false) := by
  obtain ⟨xs, rfl⟩ : ∃ xs : List SourceStep, prior = xs.reverse :=
    ⟨prior.reverse, by simp⟩
  induction xs generalizing body with
  | nil => simp [resolveMark] at found
  | cons s xs ih =>
    rw [List.reverse_cons, resolve_last] at found
    rw [List.reverse_cons, table_last]
    unfold advanceMark at found
    cases op : s.opens name with
    | some c =>
      simp [op] at found
      obtain ⟨rfl, rfl⟩ := found
      have mark : s.checkpoint = some (name, c) := by
        unfold SourceStep.opens at op
        split at op
        · split at op <;> simp_all
        · contradiction
      refine ⟨(blockTable xs.reverse).height, ?_, ?_, ?_, ?_⟩
      · simp [BlockTable.advance, op]
      · simp [BlockTable.advance, mark]
      · simp [BlockTable.advance, table_position]
      · apply inactive_rows
        · intro mem
          obtain ⟨_, _, hit⟩ := List.mem_filterMap.mp mem
          exact Nat.lt_irrefl _ (table_index hit).1
        · exact table_fresh _ (Nat.le_refl _)
    | none =>
      cases hide : s.hides name with
      | true => simp [op, hide] at found
      | false =>
        cases prev : resolveMark name xs.reverse with
        | none => simp [op, hide, prev] at found
        | some w =>
          obtain ⟨c, rest⟩ := w
          simp [op, hide, prev] at found
          obtain ⟨rfl, rfl⟩ := found
          obtain ⟨i, hit, label, drop, eq⟩ := ih prev
          have lt := (table_index hit).1
          refine ⟨i, ?_, ?_, ?_, ?_⟩
          · simp [BlockTable.advance, op, hide, hit]
          · simp [BlockTable.advance, Nat.ne_of_lt lt, label]
          · have bound := (table_index hit).2.2
            rw [table_position] at bound
            simp only [BlockTable.advance, ite_eq_right (Nat.ne_of_lt lt)]
            rw [List.drop_append_of_le_length bound, drop]
          · simp only [BlockTable.advance, bind_rows_eq _ _ _ (table_active hit), eq,
              List.foldl_append, List.foldl_cons, List.foldl_nil, stepYoung]
            simp [projectRows, rowsFor, bindingOrigins, Function.comp_def, label]

theorem table_missing {name : Nat} {prior : List SourceStep}
    (missing : resolveMark name prior = none) : (blockTable prior).lookup name = none := by
  obtain ⟨xs, rfl⟩ : ∃ xs : List SourceStep, prior = xs.reverse :=
    ⟨prior.reverse, by simp⟩
  induction xs with
  | nil => rfl
  | cons s xs ih =>
    rw [List.reverse_cons, resolve_last] at missing
    rw [List.reverse_cons, table_last]
    cases op : s.opens name with
    | some => simp [advanceMark, op] at missing
    | none =>
      cases hide : s.hides name with
      | true => simp [BlockTable.advance, op, hide]
      | false =>
        simp [advanceMark, op, hide] at missing
        simp [BlockTable.advance, op, hide, ih missing]

theorem interval_visit (name cap : Nat) (later : SuffixReads) (body : List SourceStep)
    (young : Young) (wrote : Bool) :
    (sourceBlock name later body).visit cap young wrote =
      (!wrote && !(body.any fun s => s.tree.observe cap) &&
        !reportDead (TypedUses.walk []) (body.foldl (stepYoung cap) young) later) := by
  induction body generalizing young wrote with
  | nil =>
    simp [sourceBlock, Lexical.visit, report_dead_eq rust_reports, report_dead_eq walk_reports]
  | cons s rest ih =>
    simp only [sourceBlock, Lexical.visit, ih, List.any_cons, List.foldl_cons, stepYoung,
      Bool.not_or, Bool.and_assoc]

-- Unlike sourceVerdicts this procedure never replays bindings for a
-- selected checkpoint. Scan writes starting at the saved position,
-- read that mark's column in the shared table, then check the owners.
def tableDecision (name : Nat) (prior : List SourceStep) (later : SuffixReads)
    (owners : List OwnerRow) : Option Bool :=
  let t := blockTable prior
  (t.lookup name).map fun i =>
    let cap := t.region i
    let writes := (prior.drop (t.after i)).any fun s => s.tree.observe cap
    let reads := reportDead (TypedUses.walk []) (isYoung t.rows i) later
    !writes && !reads && !stageLive cap [] owners

theorem table_decides (name : Nat) (prior : List SourceStep) (later : SuffixReads)
    (owners : List OwnerRow) :
    tableDecision name prior later owners = decideRewind name prior later owners := by
  cases found : resolveMark name prior with
  | none => simp [tableDecision, table_missing found, decideRewind, found]
  | some w =>
    obtain ⟨cap, body⟩ := w
    obtain ⟨i, hit, label, drop, eq⟩ := table_projects found
    let p := sourceBlock name later body
    have verdicts : sourceVerdicts name prior later =
        some (p.visit cap (fun _ => false) false, p.twoPass (fun _ => cap) name []) := by
      simp [sourceVerdicts, found, p]
    rw [(decision_agrees owners found verdicts).1]
    simp [tableDecision, hit, label, drop, eq, p, interval_visit, owners_agree]

-- Acceptance derives the checkpoint and the interval. The caller does
-- not have to posit a live mark, fresh column or matching local scan.
theorem table_safe {name : Nat} {prior : List SourceStep} {later : SuffixReads}
    {owners : List OwnerRow} (ok : tableDecision name prior later owners = some true) :
    ∃ earlier first body cap,
      prior = earlier ++ first :: body ∧ first.opens name = some cap ∧
      (∀ s ∈ body, s.keeps name) ∧
      ∀ (m : Watermark) (env : Values) (h after : Heap) (ctx : Context) (initial : List OwnerLocal),
        m.region = cap → AtCheckpoint m env h →
        ScopedRun m later owners body env h ⟨[], initial, []⟩ ctx after → CanRewind ctx after m := by
  rw [table_decides] at ok
  cases found : resolveMark name prior with
  | none => simp [decideRewind, found] at ok
  | some w =>
    obtain ⟨cap, body⟩ := w
    obtain ⟨earlier, first, split, opened, kept⟩ := resolve_origin found
    refine ⟨earlier, first, body, cap, split, opened, kept, ?_⟩
    intro m env h after ctx initial label start run
    subst cap
    exact decision_safe found start run ok

-- A query on the two abstract ages. Keep the owner check independent:
-- even a live linear allocation need not be reachable from the roots.
-- An unresolved interval has no exclusion proof for either age.
def tableMayReach (name : Nat) (prior : List SourceStep) (later : SuffixReads) (a : Age) : Bool :=
  decide (a = .retained) || tableDecision name prior later [] != some true

theorem table_reaches {name : Nat} {prior body : List SourceStep} {later : SuffixReads}
    {owners : List OwnerRow} {m : Watermark} {env : Values} {h after : Heap} {ctx : Context}
    {initial : List OwnerLocal} {a : Address}
    (resolved : resolveMark name prior = some (m.region, body)) (start : AtCheckpoint m env h)
    (run : ScopedRun m later owners body env h ⟨[], initial, []⟩ ctx after)
    (live : Reachable ctx after a) : tableMayReach name prior later (age m a) = true := by
  have covered := scoped_reachable_covered start run live name
  unfold tableMayReach
  cases ag : age m a with
  | retained => simp
  | young =>
    rw [ag] at covered
    simp only [table_decides, decideRewind, resolved, Option.map_some, withOwners_check,
      stageLive, Bool.not_false, Bool.and_true]
    suffices no : checkCut (compileCut (sourcePlan name m.region later body)) ≠ true by
      simp [no]
    intro ok
    obtain ⟨roots, edges, _⟩ := of_decide_eq_true ok
    rcases covered with root | ⟨b, root, edge⟩
    · exact roots root
    · cases b with
      | retained => exact edges edge
      | young => exact roots root

/-! Resolve marks from typed field calls. A method spelling alone cannot
open or close a column. Retain the named type arguments and the entire
effect row, including malformed arities, until the two classifiers run. -/
structure RegionSymbols where
  region : Nat
  watermark : Nat
  checkpoint : Nat
  commit : Nat
  rewind : Nat

structure EffectHead where
  name : Nat
  label : Option Nat
  arity : Nat

inductive TypeArgument where
  | other
  | row (hasTail : Bool) (effects : List EffectHead)

inductive HeadType where
  | other
  | named (name : Nat) (args : List TypeArgument)

def HeadType.markLabel (k : RegionSymbols) : HeadType → Option Nat
  | .named n [.row false [⟨r, some label, 0⟩]] =>
    if n = k.watermark ∧ r = k.region then some label else none
  | _ => none

-- The indexed checker uses zero for absence and stores label + 1.
def TypeArgument.rowCode (k : RegionSymbols) : TypeArgument → Nat
  | .other => 0
  | .row tail effects =>
    if tail || effects.length != 1 then 0 else
    match effects.head? with
    | none => 0
    | some e =>
      if e.name == k.region && e.arity == 0 then (e.label.map Nat.succ).getD 0 else 0

def HeadType.markCode (k : RegionSymbols) : HeadType → Nat
  | .other => 0
  | .named n args =>
    if n != k.watermark || args.length != 1 then 0 else
    (args.head?.map (TypeArgument.rowCode k)).getD 0

def decodeLabel : Nat → Option Nat
  | 0 => none
  | n + 1 => some n

theorem mark_code_eq (k : RegionSymbols) (ty : HeadType) :
    decodeLabel (ty.markCode k) = ty.markLabel k := by
  cases ty with
  | other => rfl
  | named n args =>
    rcases args with _ | ⟨arg, _ | ⟨_, _⟩⟩ <;>
      try simp [HeadType.markCode, HeadType.markLabel, decodeLabel]
    cases arg with
    | other => simp [TypeArgument.rowCode]
    | row tail effects =>
      rcases effects with _ | ⟨⟨r, label, arity⟩, _ | ⟨_, _⟩⟩ <;>
        try simp [TypeArgument.rowCode]
      cases tail <;> cases label <;> cases arity <;>
        by_cases hn : n = k.watermark <;> by_cases hr : r = k.region <;>
        simp [hn, hr]

inductive StatementPattern where
  | direct (name : Nat)
  | other (pattern : Binder)

inductive StatementCall where
  | other
  | field (op : Nat) (result : HeadType) (args : List (Option Nat × HeadType))

structure TypedStatement where
  pattern : StatementPattern
  value : Initializer
  expr : ScopedExpr
  call : StatementCall

def TypedStatement.lower (k : RegionSymbols) (label : HeadType → Option Nat)
    (s : TypedStatement) : SourceStep :=
  let pattern := match s.pattern with
    | .direct n => Binder.group [n]
    | .other p => p
  let checkpoint := match s.pattern, s.call with
    | .direct n, .field op result _ =>
      if op = k.checkpoint then (label result).map (n, ·) else none
    | _, _ => none
  let close := match s.call with
    | .field op _ [(some n, ty)] =>
      if (op == k.commit || op == k.rewind) && (label ty).isSome then some n else none
    | _ => none
  ⟨pattern, s.value, s.expr.effects, checkpoint, close⟩

def directSteps (k : RegionSymbols) (stmts : List TypedStatement) : List SourceStep :=
  stmts.map (TypedStatement.lower k (HeadType.markLabel k))

def indexedSteps (k : RegionSymbols) (stmts : List TypedStatement) : List SourceStep :=
  stmts.map (TypedStatement.lower k (decodeLabel ∘ HeadType.markCode k))

theorem typed_steps_eq (k : RegionSymbols) (stmts : List TypedStatement) :
    indexedSteps k stmts = directSteps k stmts := by
  have eq : decodeLabel ∘ HeadType.markCode k = HeadType.markLabel k :=
    funext (mark_code_eq k)
  rw [indexedSteps, eq, directSteps]

theorem typed_decisions (k : RegionSymbols) (stmts : List TypedStatement) (name : Nat)
    (later : SuffixReads) (owners : List OwnerRow) :
    tableDecision name (indexedSteps k stmts) later owners =
      decideRewind name (directSteps k stmts) later owners := by
  rw [typed_steps_eq, table_decides]

theorem typed_safe {k : RegionSymbols} {stmts : List TypedStatement} {name : Nat}
    {later : SuffixReads} {owners : List OwnerRow}
    (ok : tableDecision name (indexedSteps k stmts) later owners = some true) :
    ∃ earlier first body cap,
      directSteps k stmts = earlier ++ first :: body ∧ first.opens name = some cap ∧
      (∀ s ∈ body, s.keeps name) ∧
      ∀ (m : Watermark) (env : Values) (h after : Heap) (ctx : Context) (initial : List OwnerLocal),
        m.region = cap → AtCheckpoint m env h →
        ScopedRun m later owners body env h ⟨[], initial, []⟩ ctx after → CanRewind ctx after m := by
  rw [typed_steps_eq] at ok
  exact table_safe ok

theorem typed_reaches {k : RegionSymbols} {stmts : List TypedStatement} {name : Nat}
    {body : List SourceStep} {later : SuffixReads} {owners : List OwnerRow}
    {m : Watermark} {env : Values} {h after : Heap} {ctx : Context}
    {initial : List OwnerLocal} {a : Address}
    (resolved : resolveMark name (directSteps k stmts) = some (m.region, body))
    (start : AtCheckpoint m env h)
    (run : ScopedRun m later owners body env h ⟨[], initial, []⟩ ctx after)
    (live : Reachable ctx after a) :
    tableMayReach name (indexedSteps k stmts) later (age m a) = true := by
  rw [typed_steps_eq]
  exact table_reaches resolved start run live

/-! The compiler walks a block once, holding one set of discarded names.
Several nested rewinds may add the same name. Replacing its diagnostic
location keeps its membership, and a later binding removes the name only
after the initializer is checked. Read the suffix and the owner table
from the same block as the checkpoint, including the rewind's binder. -/
structure FlowStatement where
  stmt : TypedStatement
  owners : List OwnerRow

def FlowStatement.names (s : FlowStatement) : List Nat :=
  match s.stmt.pattern with
  | .direct n => [n]
  | .other p => p.names

def flowReads (rest : List FlowStatement) : SuffixReads :=
  rest.map fun s => (s.stmt.expr.reads, s.names)

def afterRewind (s : FlowStatement) (rest : List FlowStatement) : SuffixReads :=
  (.empty, s.names) :: flowReads rest

inductive RewindSite where
  | other
  | indirect
  | direct (name : Nat)

def FlowStatement.site (k : RegionSymbols) (s : FlowStatement) : RewindSite :=
  match s.stmt.call with
  | .field op _ [(arg, ty)] =>
    if op == k.rewind && ty.markCode k != 0 then
      match arg with
      | none => .indirect
      | some n => .direct n
    else .other
  | _ => .other

def noDead : Young := fun _ => false

def unionDead (d e : Young) : Young := fun n => d n || e n

def clearDead (names : List Nat) (d : Young) : Young :=
  fun n => if n ∈ names then false else d n

theorem clear_union (ns : List Nat) (d e : Young) :
    clearDead ns (unionDead d e) = unionDead (clearDead ns d) (clearDead ns e) := by
  funext n
  by_cases h : n ∈ ns <;> simp [clearDead, unionDead, h]

theorem reads_union (xs : SuffixReads) (d e : Young) :
    reportDead (TypedUses.walk []) (unionDead d e) xs =
      (reportDead (TypedUses.walk []) d xs || reportDead (TypedUses.walk []) e xs) := by
  simp only [report_dead_eq walk_reports, ← free_hit_eq]
  apply Bool.eq_iff_iff.mpr
  simp [List.any_eq_true, unionDead, and_or_left, exists_or]

-- A commit never adds discarded names. Failure to resolve a rewind
-- rejects the block even if the suffix contains no reads at all.
def closeColumn (k : RegionSymbols) (prior : List TypedStatement) (s : FlowStatement) :
    Bool × Young :=
  match s.site k with
  | .other => (true, noDead)
  | .indirect => (false, noDead)
  | .direct n =>
    let steps := indexedSteps k prior
    let t := blockTable steps
    match t.lookup n with
    | none => (false, noDead)
    | some i =>
      let cap := t.region i
      let writes := (steps.drop (t.after i)).any fun step => step.tree.observe cap
      (!writes && !stageLive cap [] s.owners, isYoung t.rows i)

def flowScan (k : RegionSymbols) (prior : List TypedStatement) (dead : Young) :
    List FlowStatement → Bool
  | [] => true
  | s :: rest =>
    let close := closeColumn k prior s
    !(s.stmt.expr.reads.walk []).any dead && close.1 &&
      flowScan k (prior ++ [s.stmt]) (clearDead s.names (unionDead dead close.2)) rest

-- Split the influence of the incoming set from that of all later
-- rewinds. The two sets need not be disjoint.
theorem flow_split (k : RegionSymbols) (prior : List TypedStatement) (dead : Young)
    (xs : List FlowStatement) :
    flowScan k prior dead xs =
      (!reportDead (TypedUses.walk []) dead (flowReads xs) && flowScan k prior noDead xs) := by
  induction xs generalizing prior dead with
  | nil => rfl
  | cons s rest ih =>
    let cur := closeColumn k prior s
    have empty : unionDead noDead cur.2 = cur.2 := by
      funext n
      simp [noDead, unionDead]
    have miss : (s.stmt.expr.reads.walk []).any noDead = false := by simp [noDead]
    rw [flowScan, flowScan, miss, empty, clear_union, ih,
      ih (prior ++ [s.stmt]) (clearDead s.names cur.2), reads_union]
    unfold clearDead cur
    simp only [flowReads, List.map_cons, reportDead, Bool.not_false, Bool.true_and,
      Bool.not_or, Bool.and_assoc]
    ac_rfl

theorem flow_cons (k : RegionSymbols) (prior : List TypedStatement) (s : FlowStatement)
    (rest : List FlowStatement) :
    flowScan k prior noDead (s :: rest) =
      ((closeColumn k prior s).1 &&
       !reportDead (TypedUses.walk []) (closeColumn k prior s).2 (afterRewind s rest) &&
       flowScan k (prior ++ [s.stmt]) noDead rest) := by
  have empty : unionDead noDead (closeColumn k prior s).2 = (closeColumn k prior s).2 := by
    funext n
    simp [noDead, unionDead]
  have miss : (s.stmt.expr.reads.walk []).any noDead = false := by simp [noDead]
  rw [flowScan, miss, empty, flow_split k (prior ++ [s.stmt])]
  unfold clearDead
  simp [afterRewind, reportDead, TypedUses.walk, Bool.and_assoc]

theorem flow_direct {k : RegionSymbols} {prior : List TypedStatement} {s : FlowStatement}
    {rest : List FlowStatement} {name : Nat} (site : s.site k = .direct name) :
    flowScan k prior noDead (s :: rest) = true ↔
      tableDecision name (indexedSteps k prior) (afterRewind s rest) s.owners = some true ∧
      flowScan k (prior ++ [s.stmt]) noDead rest = true := by
  rw [flow_cons]
  cases h : (blockTable (indexedSteps k prior)).lookup name <;>
    simp [closeColumn, site, tableDecision, h, and_comm, and_left_comm]

theorem flow_at {k : RegionSymbols} {prior : List TypedStatement} {before rest : List FlowStatement}
    {s : FlowStatement} {name : Nat} (site : s.site k = .direct name)
    (ok : flowScan k prior noDead (before ++ s :: rest) = true) :
    tableDecision name (indexedSteps k (prior ++ before.map FlowStatement.stmt))
      (afterRewind s rest) s.owners = some true := by
  induction before generalizing prior with
  | nil => simpa using (flow_direct site |>.mp ok).1
  | cons first before ih =>
    rw [List.cons_append, flow_cons] at ok
    simpa using ih (Bool.and_eq_true _ _ |>.mp ok).2

theorem flow_safe {k : RegionSymbols} {before rest : List FlowStatement}
    {s : FlowStatement} {name : Nat} (site : s.site k = .direct name)
    (ok : flowScan k [] noDead (before ++ s :: rest) = true) :
    ∃ earlier first body cap,
      directSteps k (before.map FlowStatement.stmt) = earlier ++ first :: body ∧
      first.opens name = some cap ∧ (∀ step ∈ body, step.keeps name) ∧
      ∀ (m : Watermark) (env : Values) (h after : Heap) (ctx : Context) (initial : List OwnerLocal),
        m.region = cap → AtCheckpoint m env h →
        ScopedRun m (afterRewind s rest) s.owners body env h ⟨[], initial, []⟩ ctx after →
        CanRewind ctx after m := by
  apply typed_safe
  simpa using flow_at site ok

theorem flow_reaches {k : RegionSymbols} {before rest : List FlowStatement}
    {s : FlowStatement} {name : Nat} {body : List SourceStep} {m : Watermark}
    {env : Values} {h after : Heap} {ctx : Context} {initial : List OwnerLocal} {a : Address}
    (site : s.site k = .direct name)
    (resolved : resolveMark name (directSteps k (before.map FlowStatement.stmt)) =
      some (m.region, body)) (start : AtCheckpoint m env h)
    (run : ScopedRun m (afterRewind s rest) s.owners body env h ⟨[], initial, []⟩ ctx after)
    (live : Reachable ctx after a) :
    age m a = .retained ∨ flowScan k [] noDead (before ++ s :: rest) = false := by
  by_cases ok : flowScan k [] noDead (before ++ s :: rest) = true
  · have accepted := flow_at site ok
    simp only [List.nil_append, typed_decisions, decideRewind, resolved, Option.map_some,
      Option.some.injEq, withOwners_check, Bool.and_eq_true] at accepted
    have covered := typed_reaches resolved start run live
    apply Or.inl
    simpa [tableMayReach, typed_decisions, decideRewind, resolved, withOwners_check,
      stageLive, accepted.1] using covered
  · exact Or.inr (Bool.eq_false_iff.mpr ok)

/-! The Rust visitor updates all live cuts after each initializer. It
retains ordered write spans and young names, without rescanning a prefix.
Compare the whole state of each live cut with its resolved interval.
The two scans share the typed input, but use different mark classifiers,
read visitors, owner lookups and write accumulation strategies. -/
structure RustCut where
  cap : Nat
  young : Young
  writes : List Location

abbrev RustMarks := Nat → Option RustCut

def RustCut.observe (c : RustCut) (k : RegionSymbols) (s : TypedStatement) : RustCut :=
  let step := s.lower k (HeadType.markLabel k)
  ⟨c.cap, stepYoung c.cap c.young step, c.writes ++ s.expr.locations c.cap⟩

def advanceCuts (k : RegionSymbols) (marks : RustMarks) (s : TypedStatement) : RustMarks :=
  let step := s.lower k (HeadType.markLabel k)
  fun n => match step.opens n with
    | some cap => some ⟨cap, noDead, []⟩
    | none => if step.hides n then none else (marks n).map fun c => c.observe k s

def rustMarks (k : RegionSymbols) (prior : List TypedStatement) : RustMarks :=
  prior.foldl (advanceCuts k) (fun _ => none)

def RustCut.matchesWindow (c : RustCut) (w : Window) : Prop :=
  c.cap = w.1 ∧ c.young = w.2.foldl (stepYoung w.1) noDead ∧
    c.writes.isEmpty = !(w.2.any fun s => s.tree.observe w.1)

def cutMatches : Option RustCut → Option Window → Prop
  | none, none => True
  | some c, some w => c.matchesWindow w
  | _, _ => False

theorem cut_extend {c : RustCut} {w : Window} (k : RegionSymbols) (s : TypedStatement)
    (h : c.matchesWindow w) :
    (c.observe k s).matchesWindow (w.1, w.2 ++ [s.lower k (HeadType.markLabel k)]) := by
  have emptyAppend (p q : List Location) : (p ++ q).isEmpty = (p.isEmpty && q.isEmpty) := by
    cases p <;> rfl
  obtain ⟨cap, young, writes⟩ := h
  have tree : (s.lower k (HeadType.markLabel k)).tree = s.expr.effects := rfl
  simp [RustCut.observe, RustCut.matchesWindow, cap, young, writes, emptyAppend, locations_agree, tree]

theorem cut_invariant (k : RegionSymbols) (prior : List TypedStatement) (n : Nat) :
    cutMatches (rustMarks k prior n) (resolveMark n (directSteps k prior)) := by
  obtain ⟨xs, rfl⟩ : ∃ xs : List TypedStatement, prior = xs.reverse :=
    ⟨prior.reverse, by simp⟩
  induction xs with
  | nil => trivial
  | cons s xs ih =>
    rw [List.reverse_cons]
    let prior := xs.reverse
    have last : rustMarks k (prior ++ [s]) = advanceCuts k (rustMarks k prior) s := by
      simp [rustMarks]
    have steps : directSteps k (prior ++ [s]) =
        directSteps k prior ++ [s.lower k (HeadType.markLabel k)] := by simp [directSteps]
    rw [last, steps, resolve_last]
    cases opened : (s.lower k (HeadType.markLabel k)).opens n with
    | some cap =>
      simp [advanceCuts, advanceMark, opened, cutMatches, RustCut.matchesWindow]
    | none =>
      cases hide : (s.lower k (HeadType.markLabel k)).hides n with
      | true =>
        simp [advanceCuts, advanceMark, opened, hide, cutMatches]
      | false =>
        simp only [advanceCuts, advanceMark, opened, hide, Bool.false_eq_true, ↓reduceIte]
        change cutMatches (rustMarks k prior n) (resolveMark n (directSteps k prior)) at ih
        cases h : rustMarks k prior n <;> cases r : resolveMark n (directSteps k prior) <;>
          simp [h, r, cutMatches] at ih ⊢
        exact cut_extend k s ih

def FlowStatement.rustSite (k : RegionSymbols) (s : FlowStatement) : RewindSite :=
  match s.stmt.call with
  | .field op _ [(arg, ty)] =>
    if op == k.rewind && (ty.markLabel k).isSome then
      match arg with
      | none => .indirect
      | some n => .direct n
    else .other
  | _ => .other

theorem site_agrees (k : RegionSymbols) (s : FlowStatement) : s.rustSite k = s.site k := by
  have code (ty : HeadType) : (ty.markLabel k).isSome = (ty.markCode k != 0) := by
    rw [← mark_code_eq]
    cases ty.markCode k <;> rfl
  unfold FlowStatement.rustSite FlowStatement.site
  split <;> simp [code]

def closeCut (k : RegionSymbols) (marks : RustMarks) (s : FlowStatement) : Bool × Young :=
  match s.rustSite k with
  | .other => (true, noDead)
  | .indirect => (false, noDead)
  | .direct n =>
    match marks n with
    | none => (false, noDead)
    | some c =>
      (c.writes.isEmpty && !(visibleOwners s.owners).any (OwnerRow.live c.cap), c.young)

theorem close_agrees (k : RegionSymbols) (prior : List TypedStatement) (s : FlowStatement) :
    closeCut k (rustMarks k prior) s = closeColumn k prior s := by
  rw [closeCut, site_agrees, closeColumn, typed_steps_eq]
  cases s.site k with
  | other | indirect => rfl
  | direct n =>
    have inv := cut_invariant k prior n
    cases found : resolveMark n (directSteps k prior) with
    | none =>
      cases hit : rustMarks k prior n <;>
        simp [hit, found, cutMatches, table_missing found] at inv ⊢
    | some w =>
      obtain ⟨cap, body⟩ := w
      obtain ⟨i, hit, label, drop, young⟩ := table_projects found
      cases c : rustMarks k prior n with
      | none => simp [c, found, cutMatches] at inv
      | some cut =>
        simp only [c, found, cutMatches, RustCut.matchesWindow] at inv
        simp [c, hit, label, drop, young, inv.1, inv.2.1, inv.2.2, owners_agree]
        rfl

def rustScan (k : RegionSymbols) (marks : RustMarks) (dead : Young) :
    List FlowStatement → Bool
  | [] => true
  | s :: rest =>
    let close := closeCut k marks s
    !(rustReads s.stmt.expr.reads).any dead && close.1 &&
      rustScan k (advanceCuts k marks s.stmt) (clearDead s.names (unionDead dead close.2)) rest

theorem scans_agree (k : RegionSymbols) (prior : List TypedStatement) (dead : Young)
    (stmts : List FlowStatement) :
    rustScan k (rustMarks k prior) dead stmts = flowScan k prior dead stmts := by
  induction stmts generalizing prior dead with
  | nil => rfl
  | cons s rest ih =>
    have last : rustMarks k (prior ++ [s.stmt]) = advanceCuts k (rustMarks k prior) s.stmt := by
      simp [rustMarks]
    simp only [rustScan, flowScan, close_agrees, rust_reports, walk_reports, ← last, ih]

theorem rust_rewind_safe {k : RegionSymbols} {before rest : List FlowStatement}
    {s : FlowStatement} {name : Nat} (site : s.rustSite k = .direct name)
    (ok : rustScan k (fun _ => none) noDead (before ++ s :: rest) = true) :
    ∃ earlier first body cap,
      directSteps k (before.map FlowStatement.stmt) = earlier ++ first :: body ∧
      first.opens name = some cap ∧ (∀ step ∈ body, step.keeps name) ∧
      ∀ (m : Watermark) (env : Values) (h after : Heap) (ctx : Context) (initial : List OwnerLocal),
        m.region = cap → AtCheckpoint m env h →
        ScopedRun m (afterRewind s rest) s.owners body env h ⟨[], initial, []⟩ ctx after →
        CanRewind ctx after m := by
  rw [site_agrees] at site
  apply flow_safe site
  rw [← scans_agree]
  exact ok

theorem rust_reaches {k : RegionSymbols} {before rest : List FlowStatement}
    {s : FlowStatement} {name : Nat} {body : List SourceStep} {m : Watermark}
    {env : Values} {h after : Heap} {ctx : Context} {initial : List OwnerLocal} {a : Address}
    (site : s.rustSite k = .direct name)
    (resolved : resolveMark name (directSteps k (before.map FlowStatement.stmt)) =
      some (m.region, body)) (start : AtCheckpoint m env h)
    (run : ScopedRun m (afterRewind s rest) s.owners body env h ⟨[], initial, []⟩ ctx after)
    (live : Reachable ctx after a) :
    age m a = .retained ∨ rustScan k (fun _ => none) noDead (before ++ s :: rest) = false := by
  rw [site_agrees] at site
  have result := flow_reaches site resolved start run live
  rw [← scans_agree] at result
  exact result

-- Two cells, taken in allocation order. The first take is not at the tip.
theorem crossing_takes :
    Balanced ⟨0, 0⟩ [] (fun _ => []) []
      (writeCell (writeCell (appendCell (appendCell (fun _ => []) 0 ⟨[], true⟩)
        0 ⟨[], true⟩) ⟨0, 0⟩ none) ⟨0, 1⟩ none) := by
  apply CutTrace.linear (xs := []) (Nat.zero_le _)
  apply CutTrace.linear (xs := []) (Nat.zero_le _)
  apply CutTrace.take (a := ⟨0, 0⟩) (c := ⟨[], true⟩) rfl
  apply CutTrace.take (a := ⟨0, 1⟩) (c := ⟨[], true⟩) rfl
  exact .done

end Vesper.StrataRegions
