/-! Chapter 26 models. The production fold is parameterized by the field
classifier and decoder used at the Loom schema boundary. The lease model
starts with an empty suite and consumes a lease after observed host exit.
-/
namespace Vesper.AnvilIntegrationSafety

def productionStep {Entry State : Type} (skip : Entry → Bool)
    (decode : State → Entry → State) (state : State) (entry : Entry) : State :=
  if skip entry then state else decode state entry

theorem dev_sandbox_preserves_published_capabilities {Entry State Caps : Type}
    (skip : Entry → Bool) (decode : State → Entry → State) (publish : State → Caps)
    (initial : State) (before overlay after : List Entry)
    (testOnly : ∀ entry ∈ overlay, skip entry = true) :
    publish ((before ++ overlay ++ after).foldl (productionStep skip decode) initial) =
      publish ((before ++ after).foldl (productionStep skip decode) initial) := by
  have ignored : ∀ (entries : List Entry) (s : State),
      (∀ e ∈ entries, skip e = true) → entries.foldl (productionStep skip decode) s = s := by
    intro entries s all
    induction entries generalizing s with
    | nil => rfl
    | cons e entries ih =>
        have skipHead := all e List.mem_cons_self
        simp only [List.foldl_cons, productionStep, skipHead, ↓reduceIte]
        exact ih s (fun x mem => all x (List.mem_cons_of_mem _ mem))
  simp only [List.foldl_append, ignored overlay _ testOnly]

def CapabilitySubset (production published : Array (Array UInt8)) : Prop :=
  ∀ (index : Nat) (name : Array UInt8), published[index]? = some name →
    ∃ source : Nat, production[source]? = some name

inductive Resource where
  | process (id : Nat)
  | container (id : Nat)
  deriving DecidableEq

inductive EndReason where
  | normal
  | abort

structure Suite where
  owned : List Resource
  running : List Resource

inductive Event where
  | start (resource : Resource)
  | exited (resource : Resource) (reason : EndReason)
  | release (resource : Resource)

private def remove (resource : Resource) (items : List Resource) : List Resource :=
  items.filter (fun item => decide (item ≠ resource))

def advance (suite : Suite) : Event → Option Suite
  | .start resource =>
      if resource ∈ suite.owned then none
      else some ⟨resource :: suite.owned, resource :: suite.running⟩
  | .exited resource _ =>
      if resource ∈ suite.running then
        some { suite with running := remove resource suite.running }
      else none
  | .release resource =>
      if resource ∈ suite.owned ∧ resource ∉ suite.running then
        some { suite with owned := remove resource suite.owned }
      else none

def ResourcesTracked (suite : Suite) : Prop :=
  suite.owned.Nodup ∧ ∀ resource ∈ suite.running, resource ∈ suite.owned

theorem advance_preserves_tracking (suite next : Suite) (event : Event)
    (tracked : ResourcesTracked suite) (step : advance suite event = some next) :
    ResourcesTracked next := by
  cases event with
  | start resource =>
      simp only [advance] at step
      split at step <;> try contradiction
      rename_i fresh
      cases step
      refine ⟨List.nodup_cons.mpr ⟨fresh, tracked.1⟩, ?_⟩
      intro item mem
      rcases List.mem_cons.mp mem with same | old
      · exact List.mem_cons.mpr (.inl same)
      · exact List.mem_cons_of_mem _ (tracked.2 item old)
  | exited resource reason =>
      simp only [advance] at step
      split at step <;> try contradiction
      cases step
      exact ⟨tracked.1, fun item mem => tracked.2 item (List.mem_filter.mp mem).1⟩
  | release resource =>
      simp only [advance] at step
      split at step <;> try contradiction
      rename_i exited
      cases step
      refine ⟨List.filter_sublist.nodup tracked.1, ?_⟩
      intro item mem
      refine List.mem_filter.mpr ⟨tracked.2 item mem, decide_eq_true ?_⟩
      rintro rfl
      exact exited.2 mem

private theorem run_preserves_tracking (events : List Event) (suite final : Suite)
    (tracked : ResourcesTracked suite) (run : events.foldlM advance suite = some final) :
    ResourcesTracked final := by
  induction events generalizing suite with
  | nil =>
      change some suite = some final at run
      cases run
      exact tracked
  | cons event rest ih =>
      cases step : advance suite event with
      | none => simp [step] at run
      | some next =>
          simp [step] at run
          exact ih next (advance_preserves_tracking suite next event tracked step) run

def finishSuite (events : List Event) : Option Suite :=
  (events.foldlM advance ⟨[], []⟩).bind fun suite =>
    if suite.owned.isEmpty then some suite else none

theorem linear_lease_leaves_zero_running_orphans (events : List Event) (final : Suite)
    (finished : finishSuite events = some final) : final.owned = [] ∧ final.running = [] := by
  unfold finishSuite at finished
  cases run : events.foldlM advance ⟨[], []⟩ with
  | none => simp [run] at finished
  | some suite =>
      have tracked := run_preserves_tracking events _ suite (by simp [ResourcesTracked]) run
      simp only [run, Option.bind_some] at finished
      split at finished <;> try contradiction
      rename_i empty
      injection finished with equal
      subst final
      have noLeases : suite.owned = [] := List.isEmpty_iff.mp empty
      refine ⟨noLeases, ?_⟩
      cases running : suite.running with
      | nil => rfl
      | cons resource rest =>
          have := tracked.2 resource (by simp [running])
          simp [noLeases] at this

theorem mixed_suite_finishes_after_both_exits :
    finishSuite [.start (.process 1), .start (.container 1), .exited (.process 1) .normal,
      .release (.process 1), .exited (.container 1) .abort, .release (.container 1)] =
      some ⟨[], []⟩ := rfl

theorem early_release_and_unconsumed_lease_are_rejected :
    finishSuite [.start (.process 1), .release (.process 1)] = none ∧
    finishSuite [.start (.container 1), .exited (.container 1) .abort] = none := ⟨rfl, rfl⟩

private def testEntry (entry : Bool × Nat) : Bool := entry.1
private def addCapability (caps : List Nat) (entry : Bool × Nat) : List Nat := caps ++ [entry.2]

theorem test_overlay_does_not_publish_a_capability :
    ([(false, 1), (true, 2), (false, 3)] : List (Bool × Nat)).foldl
        (productionStep testEntry addCapability) [] = [1, 3] ∧
      ([(false, 1), (true, 2), (false, 3)] : List (Bool × Nat)).foldl addCapability [] ≠ [1, 3] :=
  ⟨rfl, by decide⟩

end Vesper.AnvilIntegrationSafety
