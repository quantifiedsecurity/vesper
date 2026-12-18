import GhostExtracted

/-!
The scalar decisions below are extracted from ghost_transfer.ves. The graph
contains every recorded call, with its resolved lexical target and owning
function. The walk and the projection loops are represented here in Lean.
The source parser, arena traversal and machine code generators remain outside
this correspondence.
-/
namespace Vesper.GhostCorrespondence

structure Site where
  owner : UInt32
  erased : Bool
  named : Bool
  shadowed : Bool
  target : UInt32
  aliasId : UInt32
  intrinsic : Bool
  method : Bool

def classify (s : Site) (absent : UInt32) :=
  proof_target s.named s.shadowed s.target s.aliasId absent s.intrinsic s.method

def Builtin (s : Site) (absent : UInt32) : Prop :=
  s.named = true ∧ s.shadowed = false ∧ s.target = absent ∧ s.intrinsic = true

def Resolved (s : Site) (absent : UInt32) : Prop :=
  s.target ≠ absent ∧
    ((s.named = true ∧ (s.shadowed = false ∨ s.aliasId = s.target)) ∨
      (s.named = false ∧ s.method = true))

theorem emitted_target (s : Site) (absent : UInt32) :
    (classify s absent = .CheckedIntrinsic ↔ Builtin s absent) ∧
    (classify s absent = .CheckedCallee ↔ Resolved s absent) := by
  simp [classify, proof_target, Builtin, Resolved, Id.run, pure]
  grind

theorem shadowed_call (s : Site) (absent : UInt32) (named : s.named = true)
    (shadow : s.shadowed = true) (checked : classify s absent ≠ .UnprovedCall) :
    s.aliasId = s.target ∧ s.target ≠ absent := by
  obtain ⟨hb, hc⟩ := emitted_target s absent
  cases h : classify s absent with
  | CheckedIntrinsic => exact absurd (hb.mp h).2.1 (by simp [shadow])
  | CheckedCallee => simp [Resolved, named, shadow] at hc; exact (hc.mp h).symm
  | UnprovedCall => exact absurd h checked

structure Header where
  body : UInt32
  tail : UInt32
  effects : UInt64

def Header.pureRow (h : Header) (absent : UInt32) : Prop :=
  h.body ≠ absent ∧ h.tail = absent ∧ h.effects = 0

def enter (active : List UInt32) (id absent : UInt32) (h : Header) :=
  proof_step (active.contains id) (proof_header h.body absent h.tail h.effects)

theorem emitted_entry (active : List UInt32) (id absent : UInt32) (h : Header) :
    enter active id absent h = true ↔ id ∉ active ∧ h.pureRow absent := by
  simp [enter, proof_step, proof_header, Header.pureRow, Id.run, pure,
    «$block_proof_step_2», «$block_proof_header_2», «$block_proof_header_5»]
  grind


structure Program where
  absent : UInt32
  headers : UInt32 → Option Header
  calls : List Site

def children (p : Program) (id : UInt32) := p.calls.filter (fun s => s.owner == id)

def roots (p : Program) := p.calls.filter Site.erased

/-- A successful depth-first check. The memo table grows only after the
whole child list has been checked. A failed signature or an unknown target
cannot complete the transition. Other compiler gates may also reject a body. -/
inductive Walk (p : Program) : List UInt32 → List UInt32 → List Site → List UInt32 → Prop where
  | done : Walk p active memo [] memo
  | builtin : classify s p.absent = .CheckedIntrinsic →
      Walk p active memo rest out → Walk p active memo (s :: rest) out
  | cached : classify s p.absent = .CheckedCallee → s.target ∈ memo →
      Walk p active memo rest out → Walk p active memo (s :: rest) out
  | fresh : classify s p.absent = .CheckedCallee → s.target ∉ memo →
      p.headers s.target = some h → enter active s.target p.absent h = true →
      Walk p (s.target :: active) memo (children p s.target) mid →
      Walk p active (s.target :: mid) rest out → Walk p active memo (s :: rest) out

/-- The size of the fully expanded call tree. All calls in untaken
branches are counted too. Repeated invocations of a shared callee each
charge for its expansion even though the checker memoizes that callee. -/
inductive Budget (p : Program) : List Site → Nat → Prop where
  | nil : Budget p [] 0
  | builtin : Builtin s p.absent → Budget p rest n → Budget p (s :: rest) (n+1)
  | call : Resolved s p.absent → p.headers s.target = some h → h.pureRow p.absent →
      Budget p (children p s.target) m → Budget p rest n → Budget p (s :: rest) (m+n+1)

def Valid (p : Program) (memo : List UInt32) : Prop :=
  ∀ id ∈ memo, ∃ h m, p.headers id = some h ∧ h.pureRow p.absent ∧ Budget p (children p id) m

theorem memo_sound (w : Walk p active memo pending out) (v : Valid p memo) :
    Valid p out ∧ ∃ n, Budget p pending n := by
  induction w with
  | done => exact ⟨v, 0, .nil⟩
  | builtin selected _ ih =>
    obtain ⟨valid, n, rest⟩ := ih v
    exact ⟨valid, _, .builtin ((emitted_target ..).1.mp selected) rest⟩
  | cached selected known _ ih =>
    obtain ⟨h, m, present, pureRow, body⟩ := v _ known
    obtain ⟨valid, n, rest⟩ := ih v
    exact ⟨valid, _, .call ((emitted_target ..).2.mp selected) present pureRow body rest⟩
  | fresh selected _ present entry _ _ ihBody ihRest =>
    have pureRow := ((emitted_entry ..).mp entry).2
    obtain ⟨valid, m, body⟩ := ihBody v
    obtain ⟨ready, n, rest⟩ := ihRest (by
      intro id mem
      rcases List.mem_cons.mp mem with e | old
      · subst id
        exact ⟨_, m, present, pureRow, body⟩
      · exact valid id old)
    exact ⟨ready, _, .call ((emitted_target ..).2.mp selected) present pureRow body rest⟩

theorem checked_budget (w : Walk p [] [] (roots p) out) : ∃ n, Budget p (roots p) n :=
  (memo_sound w (by simp [Valid])).2

theorem append_budget (a : Budget p xs m) (b : Budget p ys n) :
    Budget p (xs ++ ys) (m+n) := by
  induction a with
  | nil => simpa using b
  | builtin ok _ ih =>
    rw [List.cons_append, Nat.succ_add]
    exact .builtin ok ih
  | call ok present pureRow body _ _ ih =>
    rw [List.cons_append, Nat.succ_add, Nat.add_assoc]
    exact .call ok present pureRow body ih

theorem sublist_budget (b : Budget p xs n) (sub : List.Sublist ys xs) :
    ∃ m, m ≤ n ∧ Budget p ys m := by
  induction sub generalizing n with
  | slnil => exact ⟨0, Nat.zero_le _, .nil⟩
  | cons _ _ ih =>
    cases b with
    | builtin _ rest | call _ _ _ _ rest =>
      obtain ⟨m, h, bm⟩ := ih rest
      exact ⟨m, by omega, bm⟩
  | cons_cons _ _ ih =>
    cases b with
    | builtin ok rest =>
      obtain ⟨m, h, bm⟩ := ih rest
      exact ⟨m+1, by omega, .builtin ok bm⟩
    | call ok present pureRow body rest =>
      obtain ⟨m, h, bm⟩ := ih rest
      refine ⟨_, ?_, .call ok present pureRow body bm⟩
      omega


theorem perm_budget (perm : List.Perm xs ys) (b : Budget p xs n) : Budget p ys n := by
  induction perm generalizing n with
  | nil => exact b
  | cons _ _ ih =>
    cases b with
    | builtin hb rest => exact .builtin hb (ih rest)
    | call hc header pureRow body rest => exact .call hc header pureRow body (ih rest)
  | swap =>
    cases b with
    | builtin hb rest =>
      cases rest with
      | builtin hb' tail => exact .builtin hb' (.builtin hb tail)
      | call hc header pureRow body tail =>
        have swapped := Budget.call hc header pureRow body (.builtin hb tail)
        exact swapped
    | call hc header pureRow body rest =>
      cases rest with
      | builtin hb tail => exact .builtin hb (.call hc header pureRow body tail)
      | call hc' header' pureRow' body' tail =>
        have swap := Budget.call hc' header' pureRow' body' (.call hc header pureRow body tail)
        simpa only [Nat.add_assoc, Nat.add_left_comm, Nat.add_comm] using swap
  | trans _ _ ih₁ ih₂ => exact ih₂ (ih₁ b)

/-- One ghost call expansion. A branch can omit calls and operand evaluation
can reorder the selected calls. Occurrences, including duplicates, are
tracked separately. No assumption of termination is part of this relation. -/
inductive Expand (p : Program) : List Site → List Site → Prop where
  | builtin : Builtin s p.absent → Expand p rest (s :: rest)
  | call : Resolved s p.absent → List.Sublist selected (children p s.target) →
      List.Perm selected actual → Expand p (actual ++ rest) (s :: rest)

theorem expand_decreases (step : Expand p next pending) (b : Budget p pending n) :
    ∃ m, m < n ∧ Budget p next m := by
  cases step with
  | builtin built =>
    cases b with
    | builtin _ rest => exact ⟨_, Nat.lt_succ_self _, rest⟩
    | call ok _ _ _ _ => exact absurd built.2.2.1 ok.1
  | call ok sub perm =>
    cases b with
    | builtin built _ => exact absurd built.2.2.1 ok.1
    | call _ _ _ body rest =>
      obtain ⟨k, h, small⟩ := sublist_budget body sub
      refine ⟨_, ?_, append_budget (perm_budget perm small) rest⟩
      omega

theorem budget_accessible (b : Budget p pending n) : Acc (Expand p) pending := by
  induction n using Nat.strongRecOn generalizing pending with
  | ind _ ih =>
    constructor
    intro next step
    obtain ⟨m, smaller, b'⟩ := expand_decreases step b
    exact ih m smaller b'

theorem checked_termination (w : Walk p [] [] (roots p) out)
    (sub : List.Sublist selected (roots p)) (perm : List.Perm selected actual) :
    Acc (Expand p) actual := by
  obtain ⟨_, b⟩ := checked_budget w
  obtain ⟨_, _, small⟩ := sublist_budget b sub
  exact budget_accessible (perm_budget perm small)


/-- A runtime loop or several visits to a shared expression may schedule a
root more than once. The bound applies to any finite such schedule. -/
theorem scheduled_budget (w : Walk p [] [] (roots p) out)
    (selected : ∀ s ∈ pending, s ∈ roots p) : ∃ n, Budget p pending n := by
  obtain ⟨_, b⟩ := checked_budget w
  induction pending with
  | nil => exact ⟨0, .nil⟩
  | cons s rest ih =>
    obtain ⟨_, _, one⟩ := sublist_budget b (List.singleton_sublist.mpr (selected s (by simp)))
    obtain ⟨_, tail⟩ := ih (fun t ht => selected t (List.mem_cons_of_mem _ ht))
    exact ⟨_, append_budget one tail⟩

theorem expand_progress (b : Budget p (s :: rest) n) :
    ∃ next, Expand p next (s :: rest) := by
  cases b with
  | builtin ok _ => exact ⟨_, .builtin ok⟩
  | call ok _ _ _ _ => exact ⟨_, .call ok (List.Sublist.refl _) (List.Perm.refl _)⟩

structure Slot (K : Type) where
  key : K
  actual : Bool
  formal : Bool

def checkedSlot (ghost : K → Bool) (s : Slot K) : Bool :=
  proof_argument s.actual s.formal && !runtime_leak s.actual (ghost s.key)

theorem emitted_slot (ghost : K → Bool) (s : Slot K) :
    checkedSlot ghost s = true ↔
      s.actual = s.formal ∧ (s.actual = false → ghost s.key = false) := by
  simp [checkedSlot, proof_argument, runtime_leak, Id.run, pure, «$block_runtime_leak_2»]

theorem keep_slot (b : Bool) : runtime_slot b = true ↔ b = false := by
  cases b <;> decide

def project (slots : List (Slot K)) :=
  slots.filter (fun s => runtime_slot s.actual)

/-- Independently filtering the formal list and the actual list preserves
the precise correspondence of every retained argument, including duplicates. -/
theorem aligned (slots : List (Slot K)) (ok : slots.all (checkedSlot ghost) = true) :
    project slots = slots.filter (fun s => runtime_slot s.formal) := by
  apply List.filter_congr
  intro s hs
  rw [((emitted_slot ghost s).mp (List.all_eq_true.mp ok s hs)).1]

/-- Reading only retained bindings gives the same ordered arguments as
the source call. Erased bindings have no runtime value at all. -/
def loadRuntime (ghost : K → Bool) (read : K → V) (s : Slot K) :=
  if ghost s.key then none else some (read s.key)

theorem relevance (slots : List (Slot K)) (ok : slots.all (checkedSlot ghost) = true)
    (read : K → V) :
    (project slots).map (loadRuntime ghost read) =
      (slots.filter (fun s => runtime_slot s.formal)).map (fun s => some (read s.key)) := by
  rw [← aligned slots ok]
  apply List.map_congr_left
  intro s hs
  obtain ⟨mem, keep⟩ := List.mem_filter.mp hs
  have present := ((emitted_slot ghost s).mp (List.all_eq_true.mp ok s mem)).2
    ((keep_slot s.actual).mp keep)
  simp [loadRuntime, present]


/-!
Trace correspondence at the call boundary. The transition relation can be
nondeterministic or recursive. Its state S is runtime control and storage.
Ghost bindings are in the separate read environment. This interface models
the effect of the two projections on calls, without implementing primitive
expression evaluation, the ownership checker or a backend here.
-/
structure Machine (S K V A : Type) where
  slots : S → List (Slot K)
  ghost : S → K → Bool
  read : S → K → V
  schedule : S → List Site
  step : S → List (Option V) → A → S → Prop

variable {S K V A : Type} {p : Program} {m : Machine S K V A}

def sourceArgs (m : Machine S K V A) (s : S) :=
  ((m.slots s).filter (fun a => runtime_slot a.formal)).map (fun a => some (m.read s a.key))

def runtimeArgs (m : Machine S K V A) (s : S) :=
  (project (m.slots s)).map (loadRuntime (m.ghost s) (m.read s))

structure Checked (p : Program) (m : Machine S K V A) : Prop where
  walk : ∃ out, Walk p [] [] (roots p) out
  slots : ∀ s, (m.slots s).all (checkedSlot (m.ghost s)) = true
  scheduled : ∀ s, ∀ site ∈ m.schedule s, site ∈ roots p

inductive Source (p : Program) (m : Machine S K V A) : S → List Site → List A → S → Prop where
  | done : Source p m s [] [] s
  | ghost : Expand p next pending → Source p m s next actions t → Source p m s pending actions t
  | call : m.step s (sourceArgs m s) a mid → Source p m mid (m.schedule mid) actions t →
      Source p m s [] (a :: actions) t

inductive Runtime (m : Machine S K V A) : S → List A → S → Prop where
  | done : Runtime m s [] s
  | call : m.step s (runtimeArgs m s) a mid → Runtime m mid actions t →
      Runtime m s (a :: actions) t

theorem arguments (c : Checked p m) (s : S) : runtimeArgs m s = sourceArgs m s :=
  relevance _ (c.slots s) _

theorem drain (b : Budget p pending n) (run : Source p m s [] actions t) :
    Source p m s pending actions t := by
  induction n using Nat.strongRecOn generalizing pending with
  | ind _ ih =>
    cases pending with
    | nil => exact run
    | cons head rest =>
      obtain ⟨_, step⟩ := expand_progress b
      obtain ⟨k, lt, b'⟩ := expand_decreases step b
      exact .ghost step (ih k lt b')

theorem no_silent_divergence (c : Checked p m) (s : S) :
    Acc (Expand p) (m.schedule s) := by
  obtain ⟨_, walk⟩ := c.walk
  obtain ⟨_, b⟩ := scheduled_budget walk (c.scheduled s)
  exact budget_accessible b

theorem trace_equivalence (c : Checked p m) (s t : S) (actions : List A) :
    Source p m s (m.schedule s) actions t ↔ Runtime m s actions t := by
  have erase {state pending trace last} (run : Source p m state pending trace last) :
      Runtime m state trace last := by
    induction run with
    | done => exact .done
    | ghost _ _ ih => exact ih
    | call step _ ih => exact .call (by rwa [arguments c]) ih
  refine ⟨erase, ?_⟩
  obtain ⟨_, walk⟩ := c.walk
  have lift (state : S) {trace last} (run : Source p m state [] trace last) :
      Source p m state (m.schedule state) trace last := by
    obtain ⟨_, b⟩ := scheduled_budget walk (c.scheduled state)
    exact drain b run
  intro run
  induction run with
  | done => exact lift _ .done
  | call step _ ih => exact lift _ (.call (by rwa [← arguments c]) ih)

end Vesper.GhostCorrespondence
