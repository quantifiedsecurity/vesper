namespace Vesper.ModalCorrespondence
open TableEquations
noncomputable section

abbrev MentionEntry := Array TypeNode → Array ListRef → Array UInt32 → UInt32 → UInt32 →
  (UInt32 → UInt32) → UInt32 → UInt32 → Bool
abbrev MentionLoop := UInt64 → UInt64 → UInt64 → UInt32 → Array ListRef → UInt32 →
  UInt32 → (UInt32 → UInt32) → Array UInt32 → Array TypeNode → Bool
abbrev MentionCut := MentionEntry × MentionLoop

def mentionSteps : Nat → MentionCut → MentionCut
  | 0, k => k
  | n + 1, k =>
    let p := mentionSteps n k
    ( «open_mentions» («open_$block_mentions_0» «open_$block_mentions_1»
        («open_$block_mentions_2» («open_$block_mentions_3» p.2))),
      «open_$block_mentions_5»
        («open_$block_mentions_6» p.1 «open_$block_mentions_8»
          («open_$block_mentions_9» («open_$block_mentions_10» («open_$block_mentions_12» p.2))))
        «open_$block_mentions_7» )

variable (a : TypeArrays) (s : Store) (lits : Array Lit)

def queryRows : QueryTables :=
  ⟨a.types, a.lists, a.words, lits, s.absent, s.modes, s.ghost, s.measure, s.ghostDecl⟩

theorem query_arena (h : a.encodes s) (values : s.literals = lits.toList.map Lit.bits) :
    (queryRows a s lits).arena = s.arena := by
  unfold queryRows QueryTables.arena Store.arena
  congr 1 <;> funext i <;>
    simp [Store.node, h.spans, h.pool, h.fields, values, receiver_type_exact] <;>
    cases a.types[i.toNat]? <;> rfl

variable (capsule key : UInt32)

def WordWindow (w : Bool × UInt64 × UInt64) : Prop :=
  ∃ (found : Bool) (start count : UInt32), w = (found, start.toUInt64, count.toUInt64)

theorem window_bounds (id : UInt32) :
    WordWindow (occurrence_window a.types a.lists id key capsule namedTag tupleTag) := by
  have wide (i : UInt32) : UInt64.ofInt ↑i.toNat = i.toUInt64 := by
    apply UInt64.toNat_inj.mp
    have small := i.toNat_lt
    simp [UInt64.ofInt]
    omega
  simp [occurrence_window, Id.run, pure, wide]
  repeat' split
  all_goals first
    | exact ⟨_, 0, 0, rfl⟩
    | exact ⟨_, _, _, rfl⟩

def probeRange (next : UInt32 → Bool) (start : UInt64) (i count : Nat) :=
  (List.range' i count).any fun j => a.check s next (start + j.toUInt64)

theorem window_probe (id : UInt32) (found : Bool) (start count : UInt32)
    (window : occurrence_window a.types a.lists id key capsule namedTag tupleTag =
        (found, start.toUInt64, count.toUInt64)) (next : UInt32 → Bool) :
    probeNode a s next id key capsule =
      (found || probeRange a s next start.toUInt64 0 count.toNat) := by
  have scan : (first_match (a.check s next) start.toUInt64 count.toUInt64 !=
      start.toUInt64 + count.toUInt64) = probeRange a s next start.toUInt64 0 count.toNat := by
    apply Bool.eq_iff_iff.mpr
    rw [occurrence_range]
    simp [probeRange, List.any_eq_true, Fin.exists_iff]
  cases found <;> simp [probeNode, occurrence, Id.run, pure, window, ← scan]

variable (q : QueryTables)

def MentionRuns (id : UInt32) (answer : Bool) : Prop :=
  ∃ bound : Nat, ∀ d fuel depth, bound ≤ d → bound ≤ fuel → bound ≤ depth →
    ∀ (k : MentionCut) (b : BaseResume),
    let peel := baseRun q depth b
    (mentionSteps d k).1 a.types a.lists a.words s.absent capsule peel id key = answer ∧
    «mentions$fuel» (m := Option) fuel a.types a.lists a.words s.absent capsule peel id key = some answer

def MentionScans (i limit start : UInt64) (answer : Bool) : Prop :=
  ∃ bound : Nat, ∀ d fuel depth, bound ≤ d → bound ≤ fuel → bound ≤ depth →
    ∀ (k : MentionCut) (b : BaseResume),
    let peel := baseRun q depth b
    (mentionSteps d k).2 i limit start capsule a.lists s.absent key peel a.words a.types = answer ∧
    «$block_mentions_5$fuel» (m := Option) fuel i limit start capsule a.lists s.absent
      key peel a.words a.types = some answer

def mentionExit : Nat := 2
def mentionBack : Nat := 5
def mentionAfterChild : Nat := 3

theorem mention_scan (next : UInt32 → Bool) (i limit start : UInt64) (n : Nat)
    (range : i.toNat + n = limit.toNat)
    (each : ∀ j ∈ List.range' i.toNat n,
      let child := occurrence_key a.words (start + j.toUInt64) s.absent
      MentionRuns a s capsule key q child (next child)) :
    MentionScans a s capsule key q i limit start (probeRange a s next start i.toNat n) := by
  induction n generalizing i with
  | zero =>
    have eq : i = limit := UInt64.toNat_inj.mp range
    subst i
    refine ⟨mentionExit, ?_⟩
    intro d fuel depth hd hf _ k b
    unfold mentionExit at hd hf
    obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le' (show 1 ≤ d by omega)
    obtain ⟨fuel, rfl⟩ := Nat.exists_eq_add_of_le' hf
    simp [probeRange, mentionSteps, Id.run, pure, «open_$block_mentions_5», «$block_mentions_5$fuel»,
      «open_$block_mentions_7», «$block_mentions_7$fuel»]
  | succ n ih =>
    have lt : i < limit := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have step := cursor_step i limit lt
    rw [List.range'_succ] at each
    have head := each i.toNat (by simp)
    simp only [UInt64.ofNat_toNat] at head
    obtain ⟨first, head⟩ := head
    obtain ⟨tail, more⟩ := ih (i + 1) (by omega) (by
      intro j hj
      rw [step] at hj
      exact each j (List.mem_cons_of_mem _ hj))
    refine ⟨max first tail + mentionBack, ?_⟩
    intro d fuel depth hd hf hdepth k b
    unfold mentionBack at hd hf hdepth
    obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le' (show 1 ≤ d by omega)
    obtain ⟨fuel, rfl⟩ := Nat.exists_eq_add_of_le' (show mentionBack ≤ fuel by unfold mentionBack; omega)
    unfold mentionBack at hf
    have child := head d (fuel + mentionAfterChild) depth (by omega)
      (by unfold mentionAfterChild; omega) (by omega) k b
    have rest := more d fuel depth (by omega) (by omega) (by omega) k b
    have scan : probeRange a s next start i.toNat (n + 1) =
        (next (occurrence_key a.words (start + i) s.absent) ||
          probeRange a s next start (i + 1).toNat n) := by
      simp [probeRange, TypeArrays.check, List.range'_succ, step]
    rw [scan, mentionSteps]
    unfold mentionAfterChild at child
    cases hit : next (occurrence_key a.words (start + i) s.absent) <;>
      simp [-UInt64.toNat_add, mentionBack, lt, Id.run, pure,
        «open_$block_mentions_5», «$block_mentions_5$fuel», «open_$block_mentions_6»,
          «$block_mentions_6$fuel», «open_$block_mentions_8», «$block_mentions_8$fuel»,
          «open_$block_mentions_9», «$block_mentions_9$fuel», «open_$block_mentions_10»,
          «$block_mentions_10$fuel», «open_$block_mentions_12», «$block_mentions_12$fuel», child.1, child.2,
          hit, rest.1, rest.2]

variable {n : Nat} (ds : Declarations n) (names : Symbols ds) (g : Table n)

theorem window_child (h : a.encodes s) (id : UInt32) (marks : UInt64)
    (start count : UInt32)
    (window : occurrence_window a.types a.lists id key names.capsule namedTag tupleTag =
      (false, start.toUInt64, count.toUInt64))
    (j : Nat) (within : j ∈ List.range' 0 count.toNat) :
    occurrence_key a.words (start.toUInt64 + j.toUInt64) s.absent ∈
      childrenAt s.arena (fieldStart s.arena ds names g [] id marks).2 := by
  have miss : ¬matchName s.arena id key := by
    intro hit
    have yes := (probe_exact h ds names g (fun _ => false) id key marks).mpr (.inl hit)
    rw [window_probe a s names.capsule key id false start count window] at yes
    simp [probeRange, TypeArrays.check] at yes
  let child := occurrence_key a.words (start.toUInt64 + j.toUInt64) s.absent
  have yes : probeNode a s (fun i => i == child) id key names.capsule = true := by
    rw [window_probe a s names.capsule key id false start count window]
    exact List.any_eq_true.mpr ⟨j, within, by simp [TypeArrays.check, child]⟩
  obtain ⟨i, mem, eq⟩ := ((probe_exact h ds names g _ id key marks).mp yes).resolve_left miss
  change child ∈ _
  exact (beq_iff_eq.mp eq) ▸ mem

def mentionEntryCost : Nat := 4

theorem mention_visits (h : a.encodes s) (aligned : q.arena = s.arena)
    {id : UInt32} {answer : Bool} (ev : Visits a s ds names g key id answer) :
    MentionRuns a s names.capsule key q id answer := by
  induction ev with
  | @step id base marks next decode _ ih =>
    rw [← aligned] at decode
    obtain ⟨depthMin, agree⟩ := query_decode q decode
    have peel (depth : Nat) (large : depthMin ≤ depth) (b : BaseResume) :
        baseRun q depth b id = base := by
      obtain ⟨extra, rfl⟩ := Nat.exists_eq_add_of_le large
      exact (Prod.mk.inj (agree extra b (fun _ _ _ _ _ _ _ _ _ => 0)).1).1
    obtain ⟨found, start, count, window⟩ := window_bounds a names.capsule key base
    rw [window_probe a s names.capsule key base found start count window]
    cases found with
    | true =>
      refine ⟨depthMin + mentionEntryCost, ?_⟩
      intro d fuel depth hd hf large k b
      unfold mentionEntryCost at hd hf large
      obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le' (show 1 ≤ d by omega)
      obtain ⟨fuel, rfl⟩ := Nat.exists_eq_add_of_le' (show mentionEntryCost ≤ fuel by unfold mentionEntryCost; omega)
      unfold namedTag tupleTag at window
      simp [mentionEntryCost, mentionSteps, Id.run, pure, «open_mentions», «mentions$fuel»,
        «open_$block_mentions_0», «$block_mentions_0$fuel», «open_$block_mentions_1»,
          «$block_mentions_1$fuel», apply_symbol, peel depth (by omega) b, window]
    | false =>
      have scan := mention_scan a s names.capsule key q next 0 count.toUInt64 start.toUInt64
        count.toNat (by simp) (by
          intro j within
          exact ih _ (window_child a s key ds names g h base marks start count window j within))
      obtain ⟨tail, more⟩ := scan
      refine ⟨max depthMin tail + mentionEntryCost, ?_⟩
      intro d fuel depth hd hf large k b
      unfold mentionEntryCost at hd hf large
      obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le' (show 1 ≤ d by omega)
      obtain ⟨fuel, rfl⟩ := Nat.exists_eq_add_of_le' (show mentionEntryCost ≤ fuel by unfold mentionEntryCost; omega)
      unfold mentionEntryCost at hf
      have rest := more d fuel depth (by omega) (by omega) (by omega) k b
      unfold namedTag tupleTag at window
      simp only [UInt64.toNat_zero] at rest
      simp [mentionEntryCost, mentionSteps, Id.run, pure, «open_mentions», «mentions$fuel»,
        «open_$block_mentions_0», «$block_mentions_0$fuel», «open_$block_mentions_2»,
          «$block_mentions_2$fuel», «open_$block_mentions_3», «$block_mentions_3$fuel», apply_symbol,
          peel depth (by omega) b, window, rest.1, rest.2]

include g in
theorem mentions_exact (h : a.encodes s) (values : s.literals = lits.toList.map Lit.bits)
    {id : UInt32} {t : Ty} (lower : LowerType s names.spell id t) :
    MentionRuns a s names.capsule key (queryRows a s lits) id (t.mentions (names.spell key)) := by
  exact mention_visits a s key _ ds names g h (query_arena a s lits h values)
    (occurrence_answer h ds names g key lower)

def executedMentions (d : Nat) (k : MentionCut) (b : BaseResume) : UInt32 → UInt32 → Bool :=
  (mentionSteps d k).1 a.types a.lists a.words s.absent capsule (baseRun (queryRows a s lits) d b)

theorem mention_batch (h : a.encodes s) (values : s.literals = lits.toList.map Lit.bits)
    (source : UInt32 → Ty) (inputs : List (UInt32 × UInt32))
    (lower : ∀ p ∈ inputs, LowerType s names.spell p.1 (source p.1)) :
    ∃ bound, ∀ d, bound ≤ d → ∀ k b, ∀ p ∈ inputs,
      let direct := executedMentions a s lits names.capsule d k b p.1 p.2
      Visits a s ds names g p.2 p.1 direct ∧
      «mentions$fuel» (m := Option) d a.types a.lists a.words s.absent names.capsule
        (baseRun (queryRows a s lits) d b) p.1 p.2 = some direct := by
  induction inputs with
  | nil => exact ⟨0, by simp⟩
  | cons p tail ih =>
    obtain ⟨rest, more⟩ := ih (fun i hi => lower i (List.mem_cons_of_mem _ hi))
    have lp := lower p List.mem_cons_self
    obtain ⟨first, hit⟩ := mentions_exact a s lits p.2 ds names g h values lp
    refine ⟨max first rest, ?_⟩
    intro d large k b i hi
    rcases List.mem_cons.mp hi with eq | mem
    · subst i
      obtain ⟨run, proof⟩ := hit d d d (by omega) (by omega) (by omega) k b
      dsimp only [executedMentions]
      rw [run]
      exact ⟨occurrence_answer h ds names g p.2 lp, proof⟩
    · exact more d (by omega) k b i mem

include g in
theorem mentions_crossing (choose : ChooseResult) (h : a.encodes s)
    (values : s.literals = lits.toList.map Lit.bits)
    (args : List (UInt32 × Value)) (formals : List UInt32)
    (ret : UInt32) (root : UInt32 → UInt32) (source : UInt32 → Ty)
    (lower : ∀ id ∈ ret :: args.map Prod.fst, LowerType s names.spell id (source id))
    (initial : Value) (required formal : UInt64) (moved exclusive : Bool) :
    ∃ bound, ∀ d, bound ≤ d → ∀ k b,
    let mentions := executedMentions a s lits names.capsule d k b
    let steps := args.flatMap (binderSteps formals ret mentions root)
    let carries := fun a => has initial.bits (restriction a) = true ∨
      ∃ arg ∈ args, ∃ key ∈ formals, (source arg.1).mentions (names.spell key) = true ∧
        (source ret).mentions (names.spell key) = true ∧ has arg.2.bits (restriction a) = true
    callRejected (steps.foldl (applyStep choose) (initial, false)).1.bits required formal moved exclusive = true ↔
      (moved = true ∧ carries .order ∧
        ¬ (has formal (restriction .order) = true ∨ has required (restriction .order) = true)) ∨
      (malformedUsage required = true ∨ ∃ a, has required (positive a) = true ∧
        (carries a ∨ has required (restriction a) = true)) ∨
      (exclusive = true ∧ carries .contention) := by
  obtain ⟨bound, batch⟩ := mention_batch a s lits ds names g h values source
    ((ret :: args.map Prod.fst).flatMap fun i => formals.map (Prod.mk i)) (by
      intro p hp
      obtain ⟨i, hi, row⟩ := List.mem_flatMap.mp hp
      obtain ⟨key, _, rfl⟩ := List.mem_map.mp row
      exact lower i hi)
  refine ⟨bound, ?_⟩
  intro d large k b
  exact occurrence_crossing choose h ds names g args formals ret
    (executedMentions a s lits names.capsule d k b) root source lower
    (fun i mem key declared => (batch d large k b (i, key) (List.mem_flatMap.mpr
      ⟨i, mem, List.mem_map.mpr ⟨key, declared, rfl⟩⟩)).1)
    initial required formal moved exclusive

end
end Vesper.ModalCorrespondence
