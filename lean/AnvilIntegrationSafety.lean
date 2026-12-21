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

-- §§1.3 and 7.4. Each macro's emitted effects must fit both its grant
-- and its caller's ceiling. A downstream tool may receive fewer rights.
-- Names here are the exact bytes supplied by the policy decoder.
abbrev Caps := Array (Array UInt8)

def permits (ceiling requested : Caps) : Bool :=
  requested.all fun name => ceiling.contains name

theorem permits_iff (ceiling requested : Caps) :
    permits ceiling requested = true ↔ CapabilitySubset ceiling requested := by
  simp only [permits, Array.all_eq_true, Array.contains_iff_mem, CapabilitySubset]
  constructor
  · intro ok i name found
    obtain ⟨bound, rfl⟩ := Array.getElem?_eq_some_iff.mp found
    exact Array.mem_iff_getElem?.mp (ok i bound)
  · intro ok i bound
    exact Array.mem_iff_getElem?.mpr (ok i _ (Array.getElem?_eq_getElem bound))

structure Expansion where
  grant : Caps
  emitted : Caps
  child : Caps

def admitPath (caller : Caps) : List Expansion → Bool
  | [] => true
  | step :: rest =>
    permits step.grant step.emitted && permits caller step.emitted &&
      permits caller step.child && admitPath step.child rest

theorem transitive_confinement (steps : List Expansion) (caller : Caps)
    (ok : admitPath caller steps = true) :
    ∀ step ∈ steps, CapabilitySubset step.grant step.emitted ∧
      CapabilitySubset caller step.emitted ∧ CapabilitySubset caller step.child := by
  induction steps generalizing caller with
  | nil => simp
  | cons head rest ih =>
    simp only [admitPath, Bool.and_eq_true, permits_iff] at ok
    obtain ⟨⟨⟨granted, within⟩, child⟩, tail⟩ := ok
    have lift (caps : Caps) (h : CapabilitySubset head.child caps) :
        CapabilitySubset caller caps := by
      intro i name found
      obtain ⟨j, hit⟩ := h i name found
      exact child j name hit
    intro step mem
    rcases List.mem_cons.mp mem with rfl | later
    · exact ⟨granted, within, child⟩
    · obtain ⟨grant, emits, passes⟩ := ih _ tail step later
      exact ⟨grant, lift _ emits, lift _ passes⟩

theorem empty_grant_blocks_emission (caller : Caps) (name : Array UInt8) :
    admitPath caller [⟨#[], #[name], #[]⟩] = false := by
  simp [admitPath, permits]

-- Forge checks the pair, not two independent sets of names. The guest
-- path is normalized by the runner and the host path canonicalized by
-- the OS before the check. This theorem starts at that boundary.
abbrev Mount := String × Array UInt8

def mountChain (inputs : List Mount) (chain : List (List Mount)) : Bool :=
  inputs.all fun input => chain.all fun grant => grant.contains input

theorem mount_chain_exact (inputs : List Mount) (chain : List (List Mount)) :
    mountChain inputs chain = true ↔
      ∀ grant ∈ chain, ∀ input ∈ inputs, input ∈ grant := by
  simp only [mountChain, List.all_eq_true, List.contains_iff_mem]
  exact ⟨fun h g hg i hi => h i hi g hg, fun h i hi g hg => h g hg i hi⟩

-- The runner checks batches of unsigned (requested, ceiling) pairs. The
-- independent comparison below also applies to the full-width clock.
abbrev Limits := List (Nat × Nat)

def resourceLimits (zero : List Bool) (fields : Limits) : Bool :=
  zero.all (fun z => !z) && fields.all (fun pair => decide (pair.1 ≤ pair.2))

theorem resource_limits_exact (zero : List Bool) (fields : Limits) :
    resourceLimits zero fields = true ↔
      true ∉ zero ∧ ∀ pair ∈ fields, pair.1 ≤ pair.2 := by
  simp only [resourceLimits, Bool.and_eq_true, List.all_eq_true, Bool.not_eq_true',
    decide_eq_true_eq]
  constructor
  · exact fun h => ⟨fun bad => Bool.noConfusion (h.1 true bad), h.2⟩
  · rintro ⟨ok, le⟩
    refine ⟨?_, le⟩
    intro b hb
    cases b with
    | false => rfl
    | true => exact False.elim (ok hb)

-- The check on a raw record is repeated after decoding a hit. Membership
-- in the checked batch is essential; a locally valid counter from a
-- different request would not establish this bound.
theorem admitted_usage_bounded {zero : List Bool} {fields : Limits}
    (accepted : resourceLimits zero fields = true)
    {requested cap used : Nat} (present : (requested, cap) ∈ fields)
    (meter : used ≤ requested) : used ≤ cap :=
  Nat.le_trans meter (((resource_limits_exact zero fields).mp accepted).2 _ present)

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

-- §7.4 Gap 15 closures: (1) grant-table construction soundness and completeness,
-- (2) host expansion lifecycle transitions (`missing -> openExp -> finished | abandoned`),
-- and (3) one transitive authority boundary across build steps, macros, editor
-- invocations, and runtime execution.

inductive GrantDecl where
  | exact (auth : Nat)
  | anyArgs (eff : Nat)
  deriving DecidableEq

def exactGrantTag : Nat := 0
def anyArgsGrantTag : Nat := 1

def encodeGrantDecl (authIdx effIdx : Nat → Option Nat) (absent : Nat) :
    GrantDecl → Nat × Nat
  | .exact a =>
      match authIdx a with
      | some idx => (exactGrantTag, idx)
      | none => (exactGrantTag, absent)
  | .anyArgs e =>
      match effIdx e with
      | some idx => (anyArgsGrantTag, idx)
      | none => (anyArgsGrantTag, absent)

def buildGrantTable (authIdx effIdx : Nat → Option Nat) (absent : Nat)
    (decls : List GrantDecl) : List (Nat × Nat) :=
  decls.map (encodeGrantDecl authIdx effIdx absent)

def grantRowMatches (aIdx eIdx : Nat) (row : Nat × Nat) : Bool :=
  decide (row = (exactGrantTag, aIdx)) || decide (row = (anyArgsGrantTag, eIdx))

def grantTablePermits (rows : List (Nat × Nat)) (aIdx eIdx : Nat) : Bool :=
  rows.any (grantRowMatches aIdx eIdx)

private theorem encode_grant_matches_iff
    (authIdx effIdx : Nat → Option Nat) (absent a e aIdx eIdx : Nat)
    (hA : authIdx a = some aIdx) (hALt : aIdx < absent)
    (hE : effIdx e = some eIdx) (hELt : eIdx < absent)
    (injA : ∀ a', authIdx a' = some aIdx → a' = a)
    (injE : ∀ e', effIdx e' = some eIdx → e' = e)
    (d : GrantDecl) :
    grantRowMatches aIdx eIdx (encodeGrantDecl authIdx effIdx absent d) = true ↔
      (d = .exact a ∨ d = .anyArgs e) := by
  simp only [grantRowMatches, Bool.or_eq_true, decide_eq_true_eq]
  cases d with
  | exact a' =>
      cases h : authIdx a' with
      | none =>
          simp only [encodeGrantDecl, h, Prod.mk.injEq, exactGrantTag, anyArgsGrantTag]
          constructor
          · rintro (⟨_, eqAbsent⟩ | ⟨badTag, _⟩)
            · exact False.elim (Nat.ne_of_lt hALt eqAbsent.symm)
            · exact Nat.noConfusion badTag
          · rintro (hEq | hBad)
            · injection hEq with hSame
              rw [hSame, hA] at h
              exact Option.noConfusion h
            · exact GrantDecl.noConfusion hBad
      | some idx =>
          simp only [encodeGrantDecl, h, Prod.mk.injEq, exactGrantTag, anyArgsGrantTag]
          constructor
          · rintro (⟨_, rfl⟩ | ⟨badTag, _⟩)
            · exact Or.inl (congrArg GrantDecl.exact (injA a' h))
            · exact Nat.noConfusion badTag
          · rintro (hEq | hBad)
            · injection hEq with hSame
              rw [hSame, hA] at h
              injection h with hIdx
              exact Or.inl ⟨rfl, hIdx⟩
            · exact GrantDecl.noConfusion hBad
  | anyArgs e' =>
      cases h : effIdx e' with
      | none =>
          simp only [encodeGrantDecl, h, Prod.mk.injEq, exactGrantTag, anyArgsGrantTag]
          constructor
          · rintro (⟨badTag, _⟩ | ⟨_, eqAbsent⟩)
            · exact Nat.noConfusion badTag
            · exact False.elim (Nat.ne_of_lt hELt eqAbsent.symm)
          · rintro (hBad | hEq)
            · exact GrantDecl.noConfusion hBad
            · injection hEq with hSame
              rw [hSame, hE] at h
              exact Option.noConfusion h
      | some idx =>
          simp only [encodeGrantDecl, h, Prod.mk.injEq, exactGrantTag, anyArgsGrantTag]
          constructor
          · rintro (⟨badTag, _⟩ | ⟨_, rfl⟩)
            · exact Nat.noConfusion badTag
            · exact Or.inr (congrArg GrantDecl.anyArgs (injE e' h))
          · rintro (hBad | hEq)
            · exact GrantDecl.noConfusion hBad
            · injection hEq with hSame
              rw [hSame, hE] at h
              injection h with hIdx
              exact Or.inr ⟨rfl, hIdx⟩

theorem grant_table_construction_exact
    (authIdx effIdx : Nat → Option Nat) (absent a e aIdx eIdx : Nat)
    (hA : authIdx a = some aIdx) (hALt : aIdx < absent)
    (hE : effIdx e = some eIdx) (hELt : eIdx < absent)
    (injA : ∀ a', authIdx a' = some aIdx → a' = a)
    (injE : ∀ e', effIdx e' = some eIdx → e' = e)
    (decls : List GrantDecl) :
    grantTablePermits (buildGrantTable authIdx effIdx absent decls) aIdx eIdx = true ↔
      (GrantDecl.exact a ∈ decls ∨ GrantDecl.anyArgs e ∈ decls) := by
  induction decls with
  | nil =>
      simp only [buildGrantTable, grantTablePermits, List.map_nil, List.any_nil]
      exact ⟨fun h => Bool.noConfusion h, fun h => by
        rcases h with h1 | h2
        · cases h1
        · cases h2⟩
  | cons d rest ih =>
      simp only [buildGrantTable, grantTablePermits, List.map_cons, List.any_cons,
        Bool.or_eq_true]
      have headIff :=
        encode_grant_matches_iff authIdx effIdx absent a e aIdx eIdx hA hALt hE hELt injA injE d
      change (grantRowMatches aIdx eIdx (encodeGrantDecl authIdx effIdx absent d) = true ∨
        grantTablePermits (buildGrantTable authIdx effIdx absent rest) aIdx eIdx = true) ↔ _
      rw [headIff, ih]
      simp only [List.mem_cons]
      exact ⟨fun h => match h with
        | .inl (.inl h1) => .inl (.inl h1)
        | .inl (.inr h2) => .inr (.inl h2)
        | .inr (.inl h3) => .inl (.inr h3)
        | .inr (.inr h4) => .inr (.inr h4),
        fun h => match h with
        | .inl (.inl h1) => .inl (.inl h1)
        | .inl (.inr h3) => .inr (.inl h3)
        | .inr (.inl h2) => .inl (.inr h2)
        | .inr (.inr h4) => .inr (.inr h4)⟩

inductive ExpPhase where
  | missing
  | openExp
  | finished
  | abandoned
  deriving DecidableEq

structure HostState where
  session : Nat
  nextId : Nat
  phase : Nat → ExpPhase

def initialHost (session : Nat) : HostState :=
  ⟨session, 0, fun _ => .missing⟩

def canBeginExpansion (st : HostState) : Option (Nat × Nat) → Bool
  | none => true
  | some (pSess, pIdx) =>
      decide (pSess = st.session) && decide (pIdx < st.nextId) &&
        decide (st.phase pIdx = .finished)

inductive HostOp where
  | begin (parent : Option (Nat × Nat))
  | finish (idx : Nat)
  | abandon (idx : Nat)

def stepHost (st : HostState) : HostOp → Option HostState
  | .begin parent =>
      if canBeginExpansion st parent then
        some ⟨st.session, st.nextId + 1,
          fun i => if i = st.nextId then .openExp else st.phase i⟩
      else none
  | .finish idx =>
      if st.phase idx = .openExp then
        some ⟨st.session, st.nextId,
          fun i => if i = idx then .finished else st.phase i⟩
      else none
  | .abandon idx =>
      if st.phase idx = .openExp then
        some ⟨st.session, st.nextId,
          fun i => if i = idx then .abandoned else st.phase i⟩
      else none

def HostLifecycleInvariant (st : HostState) : Prop :=
  ∀ i, st.nextId ≤ i → st.phase i = .missing

theorem host_step_preserves_lifecycle (st st' : HostState) (op : HostOp)
    (inv : HostLifecycleInvariant st) (step : stepHost st op = some st') :
    HostLifecycleInvariant st' ∧ st.session = st'.session ∧ st.nextId ≤ st'.nextId ∧
      (∀ i, st.phase i = .finished → st'.phase i = .finished) ∧
      (∀ i, st.phase i = .abandoned → st'.phase i = .abandoned) := by
  cases op with
  | begin parent =>
      simp only [stepHost] at step
      split at step <;> try contradiction
      cases step
      refine ⟨?_, rfl, Nat.le_succ st.nextId, ?_, ?_⟩
      · intro i hLe
        have neNext : i ≠ st.nextId := by
          rintro rfl
          exact Nat.not_succ_le_self st.nextId hLe
        simp only [neNext, ↓reduceIte]
        exact inv i (Nat.le_of_succ_le hLe)
      · intro i hFin
        have neNext : i ≠ st.nextId := by
          rintro rfl
          have hMiss := inv st.nextId (Nat.le_refl st.nextId)
          rw [hMiss] at hFin
          exact ExpPhase.noConfusion hFin
        simp only [neNext, ↓reduceIte, hFin]
      · intro i hAb
        have neNext : i ≠ st.nextId := by
          rintro rfl
          have hMiss := inv st.nextId (Nat.le_refl st.nextId)
          rw [hMiss] at hAb
          exact ExpPhase.noConfusion hAb
        simp only [neNext, ↓reduceIte, hAb]
  | finish idx =>
      simp only [stepHost] at step
      split at step <;> try contradiction
      rename_i hOpen
      cases step
      refine ⟨?_, rfl, Nat.le_refl st.nextId, ?_, ?_⟩
      · intro i hLe
        have neIdx : i ≠ idx := by
          rintro rfl
          have hMiss := inv idx hLe
          rw [hMiss] at hOpen
          exact ExpPhase.noConfusion hOpen
        simp only [neIdx, ↓reduceIte]
        exact inv i hLe
      · intro i hFin
        by_cases hEq : i = idx
        · simp only [hEq, ↓reduceIte]
        · simp only [hEq, ↓reduceIte, hFin]
      · intro i hAb
        have neIdx : i ≠ idx := by
          rintro rfl
          rw [hOpen] at hAb
          exact ExpPhase.noConfusion hAb
        simp only [neIdx, ↓reduceIte, hAb]
  | abandon idx =>
      simp only [stepHost] at step
      split at step <;> try contradiction
      rename_i hOpen
      cases step
      refine ⟨?_, rfl, Nat.le_refl st.nextId, ?_, ?_⟩
      · intro i hLe
        have neIdx : i ≠ idx := by
          rintro rfl
          have hMiss := inv idx hLe
          rw [hMiss] at hOpen
          exact ExpPhase.noConfusion hOpen
        simp only [neIdx, ↓reduceIte]
        exact inv i hLe
      · intro i hFin
        have neIdx : i ≠ idx := by
          rintro rfl
          rw [hOpen] at hFin
          exact ExpPhase.noConfusion hFin
        simp only [neIdx, ↓reduceIte, hFin]
      · intro i hAb
        by_cases hEq : i = idx
        · simp only [hEq, ↓reduceIte]
        · simp only [hEq, ↓reduceIte, hAb]

theorem host_trace_preserves_lifecycle (ops : List HostOp) (st final : HostState)
    (inv : HostLifecycleInvariant st) (run : ops.foldlM stepHost st = some final) :
    HostLifecycleInvariant final ∧ st.session = final.session ∧ st.nextId ≤ final.nextId := by
  induction ops generalizing st with
  | nil =>
      change some st = some final at run
      cases run
      exact ⟨inv, rfl, Nat.le_refl st.nextId⟩
  | cons op rest ih =>
      cases step : stepHost st op with
      | none => simp [step] at run
      | some next =>
          simp [step] at run
          obtain ⟨invNext, sameSess, leNext, _, _⟩ :=
            host_step_preserves_lifecycle st next op inv step
          obtain ⟨invFinal, sameFinal, leFinal⟩ := ih next invNext run
          exact ⟨invFinal, Eq.trans sameSess sameFinal, Nat.le_trans leNext leFinal⟩

theorem abandoned_or_open_never_parents_child (st : HostState) (pSess pIdx : Nat)
    (notDone : st.phase pIdx = .abandoned ∨ st.phase pIdx = .openExp) :
    stepHost st (.begin (some (pSess, pIdx))) = none := by
  have neFin : st.phase pIdx ≠ .finished := by
    rcases notDone with hAb | hOp
    · intro hFin; rw [hAb] at hFin; exact ExpPhase.noConfusion hFin
    · intro hFin; rw [hOp] at hFin; exact ExpPhase.noConfusion hFin
  simp only [stepHost, canBeginExpansion, decide_eq_false neFin, Bool.and_false, ↓reduceIte]

inductive BoundarySurface where
  | buildStep
  | macroExpand
  | editorInvoke
  | runtimeExec
  deriving DecidableEq

structure BoundaryStage where
  surface : BoundarySurface
  grant : Caps
  emitted : Caps
  forwarded : Caps

def stageCeiling (caller : Caps) : BoundarySurface → Caps
  | .editorInvoke => #[]
  | .buildStep => caller
  | .macroExpand => caller
  | .runtimeExec => caller

def admitBoundary (caller : Caps) : List BoundaryStage → Bool
  | [] => true
  | stage :: rest =>
      permits stage.grant stage.emitted &&
        permits (stageCeiling caller stage.surface) stage.emitted &&
        permits caller stage.forwarded &&
        admitBoundary stage.forwarded rest

private theorem stage_ceiling_subset (caller : Caps) (s : BoundarySurface) :
    CapabilitySubset caller (stageCeiling caller s) := by
  cases s with
  | editorInvoke =>
      intro i name found
      obtain ⟨lt, _⟩ := Array.getElem?_eq_some_iff.mp found
      exact False.elim (Nat.not_lt_zero i lt)
  | buildStep =>
      intro i name found
      exact ⟨i, found⟩
  | macroExpand =>
      intro i name found
      exact ⟨i, found⟩
  | runtimeExec =>
      intro i name found
      exact ⟨i, found⟩

theorem unified_authority_boundary (trace : List BoundaryStage) (caller : Caps)
    (ok : admitBoundary caller trace = true) :
    ∀ stage ∈ trace, CapabilitySubset stage.grant stage.emitted ∧
      CapabilitySubset caller stage.emitted ∧
      CapabilitySubset caller stage.forwarded ∧
      (stage.surface = .editorInvoke → CapabilitySubset #[] stage.emitted) := by
  induction trace generalizing caller with
  | nil =>
      intro stage mem
      cases mem
  | cons head rest ih =>
      simp only [admitBoundary, Bool.and_eq_true, permits_iff] at ok
      obtain ⟨⟨⟨granted, withinSurface⟩, child⟩, tail⟩ := ok
      have lift (caps : Caps) (h : CapabilitySubset head.forwarded caps) :
          CapabilitySubset caller caps := by
        intro i name found
        obtain ⟨j, hit⟩ := h i name found
        exact child j name hit
      have headWithin : CapabilitySubset caller head.emitted := by
        intro i name found
        obtain ⟨j, hit⟩ := withinSurface i name found
        exact stage_ceiling_subset caller head.surface j name hit
      intro stage mem
      rcases List.mem_cons.mp mem with rfl | later
      · refine ⟨granted, headWithin, child, ?_⟩
        intro isEd
        rw [isEd] at withinSurface
        exact withinSurface
      · obtain ⟨gSub, fEmits, fFwd, edSub⟩ := ih head.forwarded tail stage later
        exact ⟨gSub, lift _ fEmits, lift _ fFwd, edSub⟩

theorem editor_boundary_zero_authority (trace : List BoundaryStage) (root : Caps)
    (ok : admitBoundary root trace = true) (stage : BoundaryStage)
    (mem : stage ∈ trace) (isEd : stage.surface = .editorInvoke) :
    stage.emitted.size = 0 := by
  have edSub := (unified_authority_boundary trace root ok stage mem).2.2.2 isEd
  cases hSize : stage.emitted.size with
  | zero => rfl
  | succ n =>
      have bound : 0 < stage.emitted.size := by
        rw [hSize]
        exact Nat.zero_lt_succ n
      obtain ⟨j, hit⟩ := edSub 0 (stage.emitted[0]'bound) (Array.getElem?_eq_getElem bound)
      obtain ⟨jLt, _⟩ := Array.getElem?_eq_some_iff.mp hit
      exact False.elim (Nat.not_lt_zero j jLt)

end Vesper.AnvilIntegrationSafety
