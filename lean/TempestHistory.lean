/-! Chapter 25 models of symmetry reduction, append-only dependencies, and
the Nightmare page-cache fault profile. -/
namespace Vesper.Tempest.HistoryModel

inductive Walk {State : Type} (step : State → State → Prop) : State → State → Prop where
  | refl : Walk step s s
  | tail : Walk step s t → step t u → Walk step s u

structure Symmetry (State Perm : Type) where
  act : Perm → State → State
  representative : State → Perm
  canon : State → State
  represents : ∀ s, canon s = act (representative s) s
  orbit : ∀ p s, canon (act p s) = canon s

/-- Explore successors of a representative, canonicalizing each result. -/
def QuotientStep {State Perm : Type} (sym : Symmetry State Perm)
    (step : State → State → Prop) (source target : State) : Prop :=
  ∃ next, step source next ∧ sym.canon next = target

theorem canonical_walk {State Perm : Type} (sym : Symmetry State Perm)
    (step : State → State → Prop)
    (equivariant : ∀ p s t, step s t → step (sym.act p s) (sym.act p t))
    {start finish : State} (walk : Walk step start finish) :
    Walk (QuotientStep sym step) (sym.canon start) (sym.canon finish) := by
  induction walk with
  | refl => exact .refl
  | @tail t u _ edge ih =>
      apply Walk.tail ih
      refine ⟨sym.act (sym.representative t) u, ?_, sym.orbit _ _⟩
      rw [sym.represents t]
      exact equivariant _ _ _ edge

theorem symmetry_quotient_preserves_violation
    {State Perm : Type} (sym : Symmetry State Perm) (step : State → State → Prop)
    (safe : State → Prop)
    (equivariant : ∀ p s t, step s t → step (sym.act p s) (sym.act p t))
    (invariant : ∀ p s, safe (sym.act p s) ↔ safe s)
    {start finish : State} (walk : Walk step start finish) (violation : ¬ safe finish) :
    Walk (QuotientStep sym step) (sym.canon start) (sym.canon finish) ∧
      ¬ safe (sym.canon finish) := by
  refine ⟨canonical_walk sym step equivariant walk, ?_⟩
  rw [sym.represents finish, invariant]
  exact violation

private def swap (flip : Bool) (state : Bool × Bool) : Bool × Bool :=
  if flip then (state.2, state.1) else state

private def swapNeeded (state : Bool × Bool) : Bool := !state.1 && state.2

private def twoNodes : Symmetry (Bool × Bool) Bool where
  act := swap
  representative := swapNeeded
  canon state := swap (swapNeeded state) state
  represents _ := rfl
  orbit flip state := by
    obtain ⟨a, b⟩ := state
    cases flip <;> cases a <;> cases b <;> rfl

private def enableOne (source target : Bool × Bool) : Prop :=
  (source.1 = false ∧ target = (true, source.2)) ∨
    (source.2 = false ∧ target = (source.1, true))

private theorem enableOne_equivariant (flip : Bool) (s t : Bool × Bool) (step : enableOne s t) :
    enableOne (twoNodes.act flip s) (twoNodes.act flip t) := by
  cases flip
  · exact step
  · rcases step with ⟨h, rfl⟩ | ⟨h, rfl⟩
    · exact .inr ⟨h, rfl⟩
    · exact .inl ⟨h, rfl⟩

theorem symmetry_model_reaches_a_changed_representative :
    Walk (QuotientStep twoNodes enableOne) (false, false) (true, false) ∧
      ¬ ((true, false) = (false, false)) := by
  exact symmetry_quotient_preserves_violation twoNodes enableOne (· = (false, false))
    enableOne_equivariant
    (by rintro flip ⟨a, b⟩; cases flip <;> cases a <;> cases b <;> decide)
    (.tail .refl (.inr ⟨rfl, rfl⟩) : Walk enableOne (false, false) (false, true))
    (by decide)

theorem a_noninvariant_predicate_can_hide_a_violation :
    ¬ ((false, true) : Bool × Bool).1 = true ∧ (twoNodes.canon (false, true)).1 = true :=
  ⟨by decide, rfl⟩

/-! Each version is identified by its writer transaction. A transaction can
append at most one version per key. A recorded read lists the writers of the
versions it observed. Real-time precedence uses invocation and response times. -/
structure History (Txn : Type) where
  versions : Nat → List Txn
  read : Txn → Nat → Option (List Txn)
  invocation : Txn → Nat
  response : Txn → Nat
  session : Txn → Nat
  sessionIndex : Txn → Nat

def SessionBefore {Txn : Type} (history : History Txn) (a b : Txn) : Prop :=
  history.session a = history.session b ∧ history.sessionIndex a < history.sessionIndex b

def StrictSerializable {Txn : Type} (history : History Txn) (rank : Txn → Nat) : Prop :=
  (∀ {a b}, rank a = rank b → a = b) ∧
  (∀ key, (history.versions key).Pairwise (fun a b => rank a < rank b)) ∧
  (∀ reader key observed, history.read reader key = some observed →
    observed = (history.versions key).filter (fun writer => decide (rank writer < rank reader))) ∧
  (∀ a b, SessionBefore history a b → rank a < rank b) ∧
  (∀ a b, history.response a < history.invocation b → rank a < rank b)

inductive DsgEdge {Txn : Type} (history : History Txn) : Txn → Txn → Prop where
  | ww (order : history.versions key = before ++ a :: between ++ b :: after) : DsgEdge history a b
  | wr (observed : history.read reader key = some view) (visible : writer ∈ view) :
      DsgEdge history writer reader
  | rw (observed : history.read reader key = some view) (version : writer ∈ history.versions key)
      (unseen : writer ∉ view) (distinct : reader ≠ writer) : DsgEdge history reader writer
  | process (before : SessionBefore history a b) : DsgEdge history a b
  | realtime (before : history.response a < history.invocation b) : DsgEdge history a b

inductive DsgReach {Txn : Type} (edge : Txn → Txn → Prop) : Txn → Txn → Prop where
  | single : edge u v → DsgReach edge u v
  | step : edge u w → DsgReach edge w v → DsgReach edge u v

theorem dsg_edge_ordered {Txn : Type} (history : History Txn) (rank : Txn → Nat)
    (serial : StrictSerializable history rank) {a b : Txn} (edge : DsgEdge history a b) :
    rank a < rank b := by
  obtain ⟨unique, versionOrder, snapshot, process, realtime⟩ := serial
  cases edge with
  | ww order =>
      rename_i key before between after
      have ordered := versionOrder key
      rw [order] at ordered
      exact (List.pairwise_append.mp ordered).2.2 a
        (List.mem_append_right _ List.mem_cons_self) b List.mem_cons_self
  | wr observed visible =>
      rw [snapshot _ _ _ observed] at visible
      exact of_decide_eq_true (List.mem_filter.mp visible).2
  | rw observed version unseen distinct =>
      rw [snapshot _ _ _ observed] at unseen
      have notBefore : ¬ rank b < rank a := fun before =>
        unseen (List.mem_filter.mpr ⟨version, decide_eq_true before⟩)
      exact Nat.lt_of_le_of_ne (Nat.le_of_not_gt notBefore) (fun eq => distinct (unique eq))
  | process before => exact process _ _ before
  | realtime before => exact realtime _ _ before

theorem strict_serializable_implies_acyclic_dsg {Txn : Type}
    (history : History Txn) (rank : Txn → Nat) (serial : StrictSerializable history rank)
    (txn : Txn) : ¬ DsgReach (DsgEdge history) txn txn := by
  have ordered : ∀ {a b}, DsgReach (DsgEdge history) a b → rank a < rank b := by
    intro a b path
    induction path with
    | single edge => exact dsg_edge_ordered history rank serial edge
    | step edge _ ih => exact Nat.lt_trans (dsg_edge_ordered history rank serial edge) ih
  exact fun cycle => Nat.lt_irrefl _ (ordered cycle)

private def writerThenReader : History Bool where
  versions _ := [false]
  read txn _ := if txn then some [false] else none
  invocation txn := 2 * txn.toNat
  response txn := 2 * txn.toNat + 1
  session _ := 0
  sessionIndex txn := txn.toNat

theorem serial_history_with_a_dependency :
    StrictSerializable writerThenReader Bool.toNat ∧ DsgEdge writerThenReader false true := by
  refine ⟨⟨?_, ?_, ?_, ?_, ?_⟩, .wr (key := 0) (view := [false]) rfl (by simp)⟩
  · intro a b h
    cases a <;> cases b <;> simp_all
  · intro key
    simp [writerThenReader]
  · intro reader key observed result
    cases reader <;> simp [writerThenReader] at result ⊢
    exact result.symm
  · exact fun _ _ h => h.2
  · intro a b h
    cases a <;> cases b <;> simp_all [writerThenReader]

private def mutualReads : History Bool where
  versions _ := [false, true]
  read txn _ := some [!txn]
  invocation _ := 0
  response _ := 1
  session _ := 0
  sessionIndex txn := txn.toNat

theorem mutual_read_cycle_refutes_serialization (rank : Bool → Nat) :
    ¬ StrictSerializable mutualReads rank := by
  intro serial
  have first : DsgEdge mutualReads false true := .wr (key := 0) (view := [false]) rfl (by simp)
  have second : DsgEdge mutualReads true false := .wr (key := 0) (view := [true]) rfl (by simp)
  exact strict_serializable_implies_acyclic_dsg mutualReads rank serial false
    (.step first (.single second))

namespace Nightmare

structure PageCacheSlot where
  durable : Nat
  visible : Nat
  dirty : Bool

inductive SyncError where
  | eio

def writePage (page : PageCacheSlot) (value : Nat) : PageCacheSlot :=
  { page with visible := value, dirty := true }

def fsyncPage (page : PageCacheSlot) (injectEio : Bool) : PageCacheSlot × Except SyncError Unit :=
  if !page.dirty then (page, .ok ())
  else if injectEio then ({ page with dirty := false }, .error .eio)
  else ({ page with durable := page.visible, dirty := false }, .ok ())

def evictCleanOrPowerCut (page : PageCacheSlot) : PageCacheSlot :=
  { page with visible := page.durable, dirty := false }

theorem fsyncgate_retry_loses_unrewritten_page (old fresh : Nat) (changed : fresh ≠ old) :
    let page := writePage ⟨old, old, false⟩ fresh
    let failed := fsyncPage page true
    failed.2 = .error .eio ∧ (fsyncPage failed.1 false).2 = .ok () ∧
      (evictCleanOrPowerCut (fsyncPage failed.1 false).1).visible ≠ fresh := by
  simp [writePage, fsyncPage, evictCleanOrPowerCut, Ne.symm changed]

inductive Lease where
  | writable (page : PageCacheSlot)
  | poisoned (page : PageCacheSlot)
  | closed (page : PageCacheSlot)

def fencedSync (lease : Lease) (injectEio : Bool) : Option Lease :=
  match lease with
  | .writable page =>
      match fsyncPage page injectEio with
      | (after, .ok ()) => some (.writable after)
      | (after, .error .eio) => some (.poisoned after)
  | _ => none

def closeAfterRecovery (lease : Lease) : Option Lease :=
  match lease with
  | .poisoned page => some (.closed (evictCleanOrPowerCut page))
  | _ => none

theorem poisoned_lease_recovers_durable_page (page : PageCacheSlot) (injectEio : Bool) :
    let poisoned := Lease.poisoned page
    let closed := Lease.closed ⟨page.durable, page.durable, false⟩
    fencedSync poisoned injectEio = none ∧ closeAfterRecovery poisoned = some closed ∧
      fencedSync closed injectEio = none ∧ closeAfterRecovery closed = none := by
  cases page
  exact ⟨rfl, rfl, rfl, rfl⟩

theorem dirty_failure_consumes_the_writable_lease (old fresh : Nat) :
    let lease := Lease.writable (writePage ⟨old, old, false⟩ fresh)
    fencedSync lease true = some (.poisoned ⟨old, fresh, false⟩) ∧
      fencedSync lease false = some (.writable ⟨fresh, fresh, false⟩) := ⟨rfl, rfl⟩

end Nightmare
end Vesper.Tempest.HistoryModel
