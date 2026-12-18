namespace Vesper.CutCorrespondence
open ArenaCorrespondence TableEquations

/-- The executable printer drops the dead expression table at returns.
The fuel companion carries it through, so retain it in these states. -/
inductive CollectPoint where
  | entry (rows : Array Ex) (id absent : Slot) (links : Array PlaceLink)
  | init (absent id : Slot) (links : Array PlaceLink) (rows : Array Ex)
  | test (id budget absent : Slot) (links : Array PlaceLink) (rows : Array Ex)
  | read (id budget absent : Slot) (links : Array PlaceLink) (rows : Array Ex)
  | more (link : PlaceLink) (budget absent : Slot) (links : Array PlaceLink) (rows : Array Ex)
  | push (link : PlaceLink) (budget absent : Slot) (links : Array PlaceLink) (rows : Array Ex)
  | next (id budget absent : Slot) (links : Array PlaceLink) (rows : Array Ex)
  | empty (absent : Slot) (links : Array PlaceLink) (rows : Array Ex)
  | exhaust (absent : Slot) (links : Array PlaceLink) (rows : Array Ex)
  | done (link : PlaceLink) (links : Array PlaceLink) (rows : Array Ex)

abbrev CollectAnswer := UInt32 × Array PlaceLink

def collectBlock (s : CollectPoint) (k : CollectPoint → CollectAnswer) : CollectAnswer :=
  match s with
  | .entry rows id absent links =>
    open_loan_chain (fun a i l r => k (.init a i l r)) rows id absent links
  | .init a i l r => «open_$block_loan_chain_0»
      (fun j n b xs rs => k (.test j n b xs rs)) a i l r
  | .test i n a l r => «open_$block_loan_chain_1»
      (fun j m b xs rs => k (.read j m b xs rs)) (fun b xs => k (.empty b xs r)) i n a l r
  | .read i n a l r => «open_$block_loan_chain_3»
      (fun x xs => k (.done x xs r)) (fun x m b xs rs => k (.more x m b xs rs)) i n a l r
  | .more x n a l r => «open_$block_loan_chain_7»
      (fun y m b xs rs => k (.push y m b xs rs)) x n a l r
  | .push x n a l r => «open_$block_loan_chain_8»
      (fun j m b xs rs => k (.next j m b xs rs)) x n a l r
  | .next i n a l r => «open_$block_loan_chain_5»
      (fun j m b xs rs => k (.test j m b xs rs)) i n a l r
  | .empty a l r => «open_$block_loan_chain_4» (fun b xs => k (.exhaust b xs r)) a l
  | .exhaust a l _ => «open_$block_loan_chain_2» a l
  | .done x l _ => «open_$block_loan_chain_6» x l

noncomputable def collectFuel (f : Nat) (s : CollectPoint) : Option CollectAnswer :=
  match s with
  | .entry r i a l => «loan_chain$fuel» f r i a l
  | .init a i l r => «$block_loan_chain_0$fuel» f a i l r
  | .test i n a l r => «$block_loan_chain_1$fuel» f i n a l r
  | .read i n a l r => «$block_loan_chain_3$fuel» f i n a l r
  | .more x n a l r => «$block_loan_chain_7$fuel» f x n a l r
  | .push x n a l r => «$block_loan_chain_8$fuel» f x n a l r
  | .next i n a l r => «$block_loan_chain_5$fuel» f i n a l r
  | .empty a l r => «$block_loan_chain_4$fuel» f a l r
  | .exhaust a l r => «$block_loan_chain_2$fuel» f a l r
  | .done x l r => «$block_loan_chain_6$fuel» f x l r

theorem collect_step_fuel : FuelStep collectBlock collectFuel := by
  intro f s
  cases s with
  | entry r i a l => exact .inr ⟨.init a i l r, fun _ => rfl, rfl⟩
  | init a i l r => exact .inr ⟨.test i r.size.toUInt64 a l r, fun _ => rfl, rfl⟩
  | test i n a l r =>
    by_cases h : n > 0
    · refine Or.inr ⟨.read i n a l r, ?_, ?_⟩
      · simp [collectBlock, «open_$block_loan_chain_1», h, Id.run, pure]
      · simp [collectFuel, «$block_loan_chain_1$fuel», h]
    · refine Or.inr ⟨.empty a l r, ?_, ?_⟩
      · simp [collectBlock, «open_$block_loan_chain_1», h, Id.run, pure]
      · simp [collectFuel, «$block_loan_chain_1$fuel», h]
  | read i n a l r =>
    by_cases h : (place_link r i a).parent = a
    · refine Or.inr ⟨.done (place_link r i a) l r, ?_, ?_⟩
      · simp [collectBlock, «open_$block_loan_chain_3», h, Id.run, pure]
      · simp [collectFuel, «$block_loan_chain_3$fuel», h]
    · refine Or.inr ⟨.more (place_link r i a) n a l r, ?_, ?_⟩
      · simp [collectBlock, «open_$block_loan_chain_3», h, Id.run, pure]
      · simp [collectFuel, «$block_loan_chain_3$fuel», h]
  | more x n a l r => exact .inr ⟨.push x n a l r, fun _ => rfl, rfl⟩
  | push x n a l r => exact .inr ⟨.next x.parent (n-1) a (l.push x) r, fun _ => rfl, rfl⟩
  | next i n a l r => exact .inr ⟨.test i n a l r, fun _ => rfl, rfl⟩
  | empty a l r => exact .inr ⟨.exhaust a l r, fun _ => rfl, rfl⟩
  | exhaust a l _ => exact .inl ⟨(UInt32.ofInt a.toNat, l), fun _ => rfl, rfl⟩
  | done x l _ => exact .inl ⟨(x.root, l), fun _ => rfl, rfl⟩

theorem collect_run_iff (n : Nat) (s : CollectPoint) (v : CollectAnswer) :
    collectFuel n s = some v ↔ ∃ cost, cost ≤ n ∧ BlockRun collectBlock s cost v := by
  refine block_run_iff ?_ ?_ collect_step_fuel n s v
  · rintro ⟨i, links⟩
    exact ⟨(i + 1, links), by simp⟩
  · intro s
    cases s <;> rfl

abbrev Resolver := Array LoanStep
abbrev ApplyAnswer := Unit × Array LoanStep

inductive ApplyPoint where
  | entry (links : Array PlaceLink) (resolve : Resolver) (absent : Slot) (path : Array LoanStep)
  | init (absent : Slot) (links : Array PlaceLink) (path : Array LoanStep) (resolve : Resolver)
  | test (i absent : Slot) (links : Array PlaceLink) (path : Array LoanStep) (resolve : Resolver)
  | read (i absent : Slot) (links : Array PlaceLink) (path : Array LoanStep) (resolve : Resolver)
  | push (x : PlaceLink) (i absent : Slot)
      (links : Array PlaceLink) (path : Array LoanStep) (resolve : Resolver)
  | skip (i absent : Slot) (links : Array PlaceLink) (path : Array LoanStep) (resolve : Resolver)
  | more (i absent : Slot) (links : Array PlaceLink) (path : Array LoanStep) (resolve : Resolver)
  | next (i absent : Slot) (links : Array PlaceLink) (path : Array LoanStep) (resolve : Resolver)
  | done (links : Array PlaceLink) (path : Array LoanStep)
  | exit (links : Array PlaceLink) (path : Array LoanStep) (answer : Unit)

def applyBlock (s : ApplyPoint) (k : ApplyPoint → ApplyAnswer) : ApplyAnswer :=
  match s with
  | .entry l r a p => open_apply_chain (fun b xs q g => k (.init b xs q g)) l r a p
  | .init a l p r => «open_$block_apply_chain_0»
      (fun j b xs q g => k (.test j b xs q g)) a l p r
  | .test i a l p r => «open_$block_apply_chain_1»
      (fun j b xs q g => k (.read j b xs q g)) (fun q => k (.done l q)) i a l p r
  | .read i a l p r => «open_$block_apply_chain_3»
      (fun x j b xs q g => k (.push x j b xs q g)) (fun j b xs q g => k (.skip j b xs q g))
      i a l p r
  | .push x i a l p r => «open_$block_apply_chain_7»
      (fun j b xs q g => k (.more j b xs q g)) x i a l p r
  | .skip i a l p r => «open_$block_apply_chain_8»
      (fun j b xs q g => k (.more j b xs q g)) i a l p r
  | .more i a l p r => «open_$block_apply_chain_6»
      (fun j b xs q g => k (.next j b xs q g)) i a l p r
  | .next i a l p r => «open_$block_apply_chain_5»
      (fun j b xs q g => k (.test j b xs q g)) i a l p r
  | .done l p => «open_$block_apply_chain_4» (fun q u => k (.exit l q u)) p
  | .exit _ p u => «open_$block_apply_chain_2» p u

noncomputable def applyFuel (f : Nat) (s : ApplyPoint) : Option ApplyAnswer :=
  match s with
  | .entry l r a p => «apply_chain$fuel» f l r a p
  | .init a l p r => «$block_apply_chain_0$fuel» f a l p r
  | .test i a l p r => «$block_apply_chain_1$fuel» f i a l p r
  | .read i a l p r => «$block_apply_chain_3$fuel» f i a l p r
  | .push x i a l p r => «$block_apply_chain_7$fuel» f x i a l p r
  | .skip i a l p r => «$block_apply_chain_8$fuel» f i a l p r
  | .more i a l p r => «$block_apply_chain_6$fuel» f i a l p r
  | .next i a l p r => «$block_apply_chain_5$fuel» f i a l p r
  | .done l p => «$block_apply_chain_4$fuel» f l p
  | .exit l p u => «$block_apply_chain_2$fuel» f l p u

theorem apply_step_fuel : FuelStep applyBlock applyFuel := by
  intro f s
  cases s with
  | entry l r a p => exact .inr ⟨.init a l p r, fun _ => rfl, rfl⟩
  | init a l p r => exact .inr ⟨.test l.size.toUInt64 a l p r, fun _ => rfl, rfl⟩
  | test i a l p r =>
    by_cases h : i > 0
    · refine Or.inr ⟨.read i a l p r, ?_, ?_⟩
      · simp [applyBlock, «open_$block_apply_chain_1», h, Id.run, pure]
      · simp [applyFuel, «$block_apply_chain_1$fuel», h]
    · refine Or.inr ⟨.done l p, ?_, ?_⟩
      · simp [applyBlock, «open_$block_apply_chain_1», h, Id.run, pure]
      · simp [applyFuel, «$block_apply_chain_1$fuel», h]
  | read i a l p r =>
    cases h : l[(i-1).toNat]? with
    | some x =>
      refine Or.inr ⟨.push x (i-1) a l p r, ?_, ?_⟩
      · simp [applyBlock, «open_$block_apply_chain_3», h, Id.run, pure]
      · simp [applyFuel, «$block_apply_chain_3$fuel», h]
    | none =>
      refine Or.inr ⟨.skip (i-1) a l p r, ?_, ?_⟩
      · simp [applyBlock, «open_$block_apply_chain_3», h, Id.run, pure]
      · simp [applyFuel, «$block_apply_chain_3$fuel», h]
  | push x i a l p r =>
    exact .inr ⟨.more i a l (pushStep p (read_link r x i a)) r, fun _ => rfl, rfl⟩
  | skip i a l p r => exact .inr ⟨.more i a l p r, fun _ => rfl, rfl⟩
  | more i a l p r => exact .inr ⟨.next i a l p r, fun _ => rfl, rfl⟩
  | next i a l p r => exact .inr ⟨.test i a l p r, fun _ => rfl, rfl⟩
  | done l p => exact .inr ⟨.exit l p (), fun _ => rfl, rfl⟩
  | exit _ p u => exact .inl ⟨(u, p), fun _ => rfl, rfl⟩

theorem apply_run_iff (n : Nat) (s : ApplyPoint) (v : ApplyAnswer) :
    applyFuel n s = some v ↔ ∃ cost, cost ≤ n ∧ BlockRun applyBlock s cost v := by
  refine block_run_iff ?_ ?_ apply_step_fuel n s v
  · rintro ⟨u, path⟩
    refine ⟨(u, path.push (unknownPosition 0)), ?_⟩
    intro h
    have := congrArg (fun x : ApplyAnswer => x.2.size) h
    simp at this
  · intro s
    cases s <;> rfl

def ExecutablePath (rows : Array Ex) (isRange : UInt32 → Bool) (bound : Slot → Slot)
    (id absent : Slot) (root : UInt32) (path : Array LoanStep) :=
  ∃ links n m,
    BlockRun collectBlock (.entry rows id absent #[]) n (root, links) ∧
    BlockRun applyBlock (.entry links (resolvedSteps links (fun arg => resolvedIndex rows isRange bound arg absent) absent)
      absent #[]) m ((), path)

theorem executable_result (rows : Array Ex) (isRange : UInt32 → Bool) (bound : Slot → Slot)
    (id absent : Slot) (root : UInt32) (path : Array LoanStep) :
    ExecutablePath rows isRange bound id absent root path ↔
      ∃ fuel, buildPath rows isRange bound id absent fuel = some (root, path) := by
  let resolve := fun links => resolvedSteps links (fun arg => resolvedIndex rows isRange bound arg absent) absent
  constructor
  · rintro ⟨links, n, m, first, second⟩
    let fuel := max n m
    have one : «loan_chain$fuel» fuel rows id absent #[] = some (root, links) :=
      (collect_run_iff fuel (.entry rows id absent #[]) _).mpr ⟨_, Nat.le_max_left .., first⟩
    have two : «apply_chain$fuel» fuel links (resolve links) absent #[] = some ((), path) :=
      (apply_run_iff fuel (.entry links (resolve links) absent #[]) _).mpr ⟨_, Nat.le_max_right .., second⟩
    exact ⟨fuel, by simp [buildPath, one, two, resolve]⟩
  · rintro ⟨fuel, success⟩
    cases h : collectFuel fuel (.entry rows id absent #[]) with
    | none =>
      change «loan_chain$fuel» (m := Option) fuel rows id absent #[] = none at h
      simp [buildPath, h] at success
    | some value =>
      obtain ⟨x, links⟩ := value
      obtain ⟨n, _, first⟩ := (collect_run_iff ..).mp h
      change «loan_chain$fuel» fuel rows id absent #[] = some (x, links) at h
      cases e : applyFuel fuel (.entry links (resolve links) absent #[]) with
      | none =>
        change «apply_chain$fuel» (m := Option) fuel links (resolve links) absent #[] = none at e
        simp [buildPath, h, e, resolve] at success
      | some result =>
        obtain ⟨_, ys⟩ := result
        obtain ⟨m, _, second⟩ := (apply_run_iff ..).mp e
        change «apply_chain$fuel» fuel links (resolve links) absent #[] = some ((), ys) at e
        simp [buildPath, h, e, resolve] at success
        obtain ⟨rfl, rfl⟩ := success
        exact ⟨_, n, m, first, second⟩

theorem executable_source (rows : Array Ex) (isRange : UInt32 → Bool) (bound : Slot → Slot)
    (id absent : Slot) (fits : rows.size < 2^64)
    (root : UInt32) (path : Array LoanStep) (named : root ≠ symbol absent) :
    ExecutablePath rows isRange bound id absent root path ↔
    ∃ links, SourcePath rows absent id root links ∧ links.length < rows.size ∧
      path = pathRows (sourceSteps rows isRange bound absent links) := by
  rw [executable_result]
  constructor
  · rintro ⟨fuel, success⟩
    obtain ⟨links, source, size, _, eq⟩ := (source_path rows isRange bound id absent
      fits fuel root path named).mp success
    exact ⟨links, source, size, eq⟩
  · rintro ⟨links, source, len, eq⟩
    refine ⟨chainFuel links.length, ?_⟩
    exact (source_path rows isRange bound id absent fits _ root path named).mpr
      ⟨links, source, len, Nat.le_refl _, eq⟩

open ScopedMemory

theorem executable_serializable {written : Slot → Bool} {env : Env}
    {facts : List Edge} {slots width : Nat}
    {layout : Layout} {origin : BitVec width}
    {stored post : Array LoanStep} {loans later : Array ArgumentLoan}
    {index absent marker : Slot} {exclusive priorExclusive : Bool} {kind : UInt8}
    {rows : Array Ex} {isRange : UInt32 → Bool} {bound : Slot → Slot}
    {root : UInt32} {left right : Slot} {lhs rhs : Array LoanStep}
    (fits : rows.size < 2^64) (named : root ≠ symbol absent)
    (sourceX : ExecutablePath rows isRange bound left absent root lhs)
    (sourceY : ExecutablePath rows isRange bound right absent root rhs)
    (checkedRun : Walk written env facts) (limits : Bounded slots facts)
    (space : stored.size + rhs.size + post.size < 2^64)
    (capacity : loans.size + 1 + later.size < 2^64) (included : marker.toNat ≤ loans.size)
    (writer : exclusive = true ∨ priorExclusive = true)
    (allowed :
      let added := (store_loan stored loans index rhs priorExclusive kind).2
      let records := added.2 ++ later
      let overlaps := fun (loan : ArgumentLoan) =>
        overlapFor lhs (added.1 ++ post)
          (endpointOrder slots facts) loan.start absent lhs.size.toUInt64 loan.count
      firstFor records (loanHit records overlaps index exclusive false) marker = none)
    {first second : List Op} {s t : State}
    (x : ∀ links, SourcePath rows absent left root links → ∀ op ∈ first,
      Granted origin layout env absent (sourceSteps rows isRange bound absent links) op)
    (y : ∀ links, SourcePath rows absent right root links → ∀ op ∈ second,
      Granted origin layout env absent (sourceSteps rows isRange bound absent links) op)
    (trace : Schedule first second s t) :
    t = ScopedMemory.run false second (ScopedMemory.run true first s) := by
  obtain ⟨xs, leftPath, lenX, rfl⟩ :=
    (executable_source rows isRange bound left absent fits root lhs named).mp sourceX
  obtain ⟨ys, rightPath, lenY, rfl⟩ :=
    (executable_source rows isRange bound right absent fits root rhs named).mp sourceY
  exact checked_serializable checkedRun limits
    (by simpa [sourceSteps] using Nat.lt_trans lenX fits)
    (by simpa [sourceSteps] using Nat.lt_trans lenY fits)
    space capacity included writer allowed (x xs leftPath) (y ys rightPath) trace

end Vesper.CutCorrespondence
