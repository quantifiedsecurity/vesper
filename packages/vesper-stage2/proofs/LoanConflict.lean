namespace Vesper.CutCorrespondence
open ScopedMemory

def argumentKind : UInt8 := 0

def Competes (index : Slot) (exclusive probe : Bool) (loan : ArgumentLoan) : Prop :=
  loan.binding = index ∧ (probe = false ∨ loan.kind ≠ argumentKind) ∧
    (exclusive = true ∨ loan.exclusive = true)

def loanHit (loans : Array ArgumentLoan) (overlaps : ArgumentLoan → Bool)
    (index : Slot) (exclusive probe : Bool) (i : Slot) :=
  loan_conflict loans ((loans[i.toNat]?.map overlaps).getD false) index exclusive probe i

def readHit (loans : Array ArgumentLoan) (overlaps : ArgumentLoan → Bool) (index i : Slot) :=
  match_read_conflict loans ((loans[i.toNat]?.map overlaps).getD false) index i

def flags (len : Nat) (hit : Slot → Bool) : Array Bool :=
  Array.ofFn (fun i : Fin len => hit i.val.toUInt64)

noncomputable def firstFor (loans : Array ArgumentLoan) (hit : Slot → Bool) (first : Slot) :=
  first_conflict loans (flags loans.size hit) first

theorem emitted_loan_conflict (loans : Array ArgumentLoan) (overlaps : ArgumentLoan → Bool)
    (index : Slot) (exclusive probe : Bool) (i : Slot) :
    loanHit loans overlaps index exclusive probe i = true ↔
    ∃ loan, loans[i.toNat]? = some loan ∧ Competes index exclusive probe loan ∧ overlaps loan = true := by
  simp [loanHit, loan_conflict, Id.run, pure, Competes, argumentKind]
  cases loans[i.toNat]? <;> simp <;> grind

theorem missing_flag (hits : Array Bool) (i n : Slot) (missing : hits[i.toNat]? = none) :
    find_loan hits n i = i := by
  rw [find_loan]
  simp [next_loan, missing, Id.run, pure, bind]

theorem emitted_find_loan (len : Nat) (hit : Slot → Bool) (i n : Slot)
    (fits : i.toNat + n.toNat < 2^64) (bound : i.toNat + n.toNat ≤ len ∨ n = 0) :
    let result := find_loan (flags len hit) n i
    i.toNat ≤ result.toNat ∧ result.toNat ≤ i.toNat + n.toNat ∧
      (∀ k : Slot, i.toNat ≤ k.toNat → k.toNat < result.toNat → hit k = false) ∧
      (result.toNat = i.toNat + n.toNat ∨ hit result = true) := by
  rw [find_loan]
  by_cases done : n = 0
  · simp [done, Id.run, pure, bind]
    omega
  have pos : 0 < n.toNat := Nat.pos_of_ne_zero fun e => done (UInt64.toNat_inj.mp e)
  have sub : (n - 1).toNat = n.toNat - 1 := by
    rw [UInt64.toNat_sub_of_le n 1 (UInt64.le_iff_toNat_le.mpr pos)]
    rfl
  have inc : (i + 1).toNat = i.toNat + 1 := by
    rw [UInt64.toNat_add, Nat.mod_eq_of_lt]
    · rfl
    · change i.toNat + 1 < 2^64
      omega
  have room := bound.resolve_right done
  have atI : (flags len hit)[i.toNat]? = some (hit i) := by
    have lt : i.toNat < len := by omega
    simp [flags, lt]
  cases current : hit i
  · obtain ⟨after, before, misses, last⟩ := emitted_find_loan len hit (i + 1) (n - 1) (by omega) (by omega)
    simp [next_loan, atI, done, current, Id.run, bind, pure]
    refine ⟨by omega, by omega, ?_, ?_⟩
    · intro k lo hi
      rcases Nat.eq_or_lt_of_le lo with eq | lt
      · rw [← UInt64.toNat_inj.mp eq]
        exact current
      · exact misses k (by omega) hi
    · exact last.imp_left fun _ => by omega
  · simp [next_loan, atI, done, current, Id.run, pure, bind]
    omega
termination_by n.toNat
decreasing_by omega

theorem indexed_step_exact (path : Array LoanStep) (i : Slot) :
    indexed_step path i = true ↔
      ∃ step, path[i.toNat]? = some step ∧ step.kind ≠ fieldKind := by
  simp [indexed_step, fieldKind, Id.run, pure]
  cases path[i.toNat]? <;> simp

theorem sequence_prefix_exact (path : Array LoanStep) (fits : path.size < 2^64) :
    let n := sequence_prefix path (flags path.size (indexed_step path))
    n.toNat ≤ path.size ∧
      (∀ i : Slot, i.toNat < n.toNat → ∀ step, path[i.toNat]? = some step → step.kind = fieldKind) ∧
      (n.toNat = path.size ∨ ∃ step, path[n.toNat]? = some step ∧ step.kind ≠ fieldKind) := by
  have size : path.size.toUInt64.toNat = path.size := Nat.mod_eq_of_lt fits
  obtain ⟨_, bound, prior, last⟩ := emitted_find_loan path.size (indexed_step path) 0 path.size.toUInt64 (by simp [size, fits]) (by simp [size])
  simp only [UInt64.toNat_zero, Nat.zero_add, size] at bound last
  refine ⟨bound, ?_, last.imp_right (indexed_step_exact path _).mp⟩
  intro i lt step hit
  apply Classical.byContradiction
  intro diff
  have pos := (indexed_step_exact path i).mpr ⟨step, hit, diff⟩
  exact Bool.false_ne_true ((prior i (Nat.zero_le _) lt).symm.trans pos)

theorem emitted_first_conflict (loans : Array ArgumentLoan) (hit : Slot → Bool) (first : Slot)
    (fits : loans.size < 2^64) :
    firstFor loans hit first =
      loans[(find_loan (flags loans.size hit) (loans.size - first.toNat).toUInt64 first).toNat]? := by
  have size : loans.size.toUInt64.toNat = loans.size := by simp [Nat.mod_eq_of_lt fits]
  simp [firstFor, first_conflict, Id.run, pure, UInt64.lt_iff_toNat_lt, Nat.mod_eq_of_lt fits]
  split
  · rename_i lt
    have sub : loans.size.toUInt64 - first = (loans.size - first.toNat).toUInt64 := by
      apply UInt64.toNat_inj.mp
      rw [UInt64.toNat_sub_of_le _ _ (UInt64.le_iff_toNat_le.mpr (by omega))]
      simp [Nat.mod_eq_of_lt (show loans.size - first.toNat < 2^64 by omega), size]
    rw [sub]
  · rename_i ge
    rw [Nat.sub_eq_zero_of_le (Nat.le_of_not_gt ge), find_loan]
    simp [Id.run, pure, bind, Nat.le_of_not_gt ge]

theorem no_conflict (loans : Array ArgumentLoan) (hit : Slot → Bool) (first : Slot)
    (fits : loans.size < 2^64) :
    firstFor loans hit first = none ↔
      ∀ k : Slot, first.toNat ≤ k.toNat → k.toNat < loans.size → hit k = false := by
  rw [emitted_first_conflict _ _ _ fits, Array.getElem?_eq_none_iff]
  have n : (loans.size - first.toNat).toUInt64.toNat = loans.size - first.toNat := by
    simp [Nat.mod_eq_of_lt (show loans.size - first.toNat < 2^64 by omega)]
  have bound : first.toNat + (loans.size - first.toNat).toUInt64.toNat < 2^64 := by
    have := first.toNat_lt
    omega
  obtain ⟨after, before, misses, last⟩ := emitted_find_loan loans.size hit first _ bound (by rw [← UInt64.toNat_inj]; simp; omega)
  constructor
  · exact fun past k lo hi => misses k lo (by omega)
  · intro clear
    apply Nat.le_of_not_gt
    intro early
    have here := clear _ after (by omega)
    rcases last with done | yes
    · omega
    · rw [here] at yes
      contradiction

theorem checked_loans (loans : Array ArgumentLoan) (overlaps : ArgumentLoan → Bool)
    (index first : Slot) (exclusive probe : Bool) (fits : loans.size < 2^64) :
    firstFor loans (loanHit loans overlaps index exclusive probe) first = none ↔
      ∀ (i : Nat) (loan : ArgumentLoan), first.toNat ≤ i → loans[i]? = some loan →
        Competes index exclusive probe loan → overlaps loan = false := by
  rw [no_conflict _ _ _ fits]
  constructor
  · intro ok i loan lo row competition
    obtain ⟨hi, _⟩ := Array.getElem?_eq_some_iff.mp row
    have fitsI : i.toUInt64.toNat = i := by
      simp [Nat.mod_eq_of_lt (show i < 2^64 by omega)]
    have clear := ok i.toUInt64 (by omega) (by omega)
    rw [← Bool.not_eq_true]
    intro hit
    have yes := (emitted_loan_conflict loans overlaps index exclusive probe i.toUInt64).mpr
      ⟨loan, by rw [fitsI, row], competition, hit⟩
    simp [clear] at yes
  · intro ok k lo _
    rw [← Bool.not_eq_true]
    intro hit
    obtain ⟨loan, row, competition, yes⟩ :=
      (emitted_loan_conflict loans overlaps index exclusive probe k).mp hit
    simp [ok k.toNat loan lo row competition] at yes

theorem reported_loan (loans : Array ArgumentLoan) (overlaps : ArgumentLoan → Bool)
    (index first : Slot) (exclusive probe : Bool) (fits : loans.size < 2^64)
    (loan : ArgumentLoan)
    (reported : firstFor loans (loanHit loans overlaps index exclusive probe) first =
      some loan) :
    ∃ i : Nat, first.toNat ≤ i ∧ loans[i]? = some loan ∧
      Competes index exclusive probe loan ∧ overlaps loan = true ∧
      ∀ (j : Nat) (other : ArgumentLoan), first.toNat ≤ j → j < i → loans[j]? = some other →
        Competes index exclusive probe other → overlaps other = false := by
  let hit := loanHit loans overlaps index exclusive probe
  let budget := (loans.size - first.toNat).toUInt64
  have n : budget.toNat = loans.size - first.toNat := by
    simp [budget, Nat.mod_eq_of_lt (show loans.size - first.toNat < 2^64 by omega)]
  have bound : first.toNat + budget.toNat < 2^64 := by
    have := first.toNat_lt
    omega
  rw [emitted_first_conflict _ _ _ fits] at reported
  change loans[(find_loan (flags loans.size hit) budget first).toNat]? = some loan at reported
  obtain ⟨limit, _⟩ := Array.getElem?_eq_some_iff.mp reported
  obtain ⟨after, _, misses, last⟩ := emitted_find_loan loans.size hit first budget bound (by rw [← UInt64.toNat_inj]; simp; omega)
  have selected := last.resolve_left (by omega)
  obtain ⟨found, atRow, competition, yes⟩ :=
    (emitted_loan_conflict loans overlaps index exclusive probe _).mp selected
  rw [reported] at atRow
  cases Option.some.inj atRow
  refine ⟨_, after, reported, competition, yes, ?_⟩
  intro j other lo hi row competes
  have exact : j.toUInt64.toNat = j := by
    simp [Nat.mod_eq_of_lt (show j < 2^64 by omega)]
  have no := misses j.toUInt64 (by omega) (by omega)
  rw [← Bool.not_eq_true]
  intro overlap
  have conflict := (emitted_loan_conflict loans overlaps index exclusive probe j.toUInt64).mpr
    ⟨other, by rw [exact, row], competes, overlap⟩
  exact Bool.noConfusion (conflict.symm.trans no)

/-- For a real check (outside the sequence probe), either exclusive
direction requires disjoint paths. The start marker may exclude
older loan groups but must include this registration. -/
theorem checked_serializable {written : Slot → Bool} {env : Env}
    {facts : List Edge} {slots width : Nat}
    {layout : Layout} {origin : BitVec width}
    {stored post : Array LoanStep} {loans later : Array ArgumentLoan}
    {index absent marker : Slot} {exclusive priorExclusive : Bool} {kind : UInt8}
    {xs ys : List LoanStep}
    (checkedRun : Walk written env facts) (limits : Bounded slots facts)
    (countX : xs.length < 2^64) (countY : ys.length < 2^64)
    (space : stored.size + (pathRows ys).size + post.size < 2^64)
    (capacity : loans.size + 1 + later.size < 2^64) (included : marker.toNat ≤ loans.size)
    (writer : exclusive = true ∨ priorExclusive = true)
    (allowed :
      let added := (store_loan stored loans index (pathRows ys) priorExclusive kind).2
      let records := added.2 ++ later
      let overlaps := fun (loan : ArgumentLoan) =>
        overlapFor (pathRows xs) (added.1 ++ post)
          (endpointOrder slots facts) loan.start absent (pathRows xs).size.toUInt64 loan.count
      firstFor records (loanHit records overlaps index exclusive false) marker = none)
    {first second : List Op} {s t : State}
    (x : ∀ op ∈ first, Granted origin layout env absent xs op)
    (y : ∀ op ∈ second, Granted origin layout env absent ys op)
    (trace : Schedule first second s t) :
    t = ScopedMemory.run false second (ScopedMemory.run true first s) := by
  let added := (store_loan stored loans index (pathRows ys) priorExclusive kind).2
  let records := added.2 ++ later
  have fits : records.size < 2^64 := by
    simpa [records, added, emitted_store_loan, Nat.add_assoc] using capacity
  have row := registered_loan stored (pathRows ys) loans later index priorExclusive kind
  have separated := (checked_loans records _ index marker exclusive false fits).mp allowed
    loans.size _ included row ⟨rfl, .inl rfl, writer⟩
  exact registered_serializable checkedRun limits countX countY space row separated x y trace

def elementMatchKind : UInt8 := 3

theorem emitted_match_read (loans : Array ArgumentLoan) (overlaps : ArgumentLoan → Bool)
    (index : Slot) :
    readHit loans overlaps index =
      loanHit loans (fun loan => loan.kind == elementMatchKind && overlaps loan)
        index false false := by
  funext i
  simp [readHit, loanHit, match_read_conflict, loan_conflict, Id.run, pure, elementMatchKind]
  cases loans[i.toNat]? <;> simp <;> grind

theorem match_read_accepted (loans : Array ArgumentLoan) (overlaps : ArgumentLoan → Bool)
    (index : Slot) (fits : loans.size < 2^64) :
    firstFor loans (readHit loans overlaps index) 0 = none ↔
      ∀ (i : Nat) (loan : ArgumentLoan), loans[i]? = some loan →
        loan.kind = elementMatchKind → loan.binding = index → loan.exclusive = true →
          overlaps loan = false := by
  rw [emitted_match_read, checked_loans _ _ _ _ _ _ fits]
  simp [Competes]
  grind

/-- A checked read and the exclusive match view can be interleaved
over any two covered traces, including later nested loan groups. -/
theorem match_serializable {written : Slot → Bool} {env : Env}
    {facts : List Edge} {slots width : Nat}
    {layout : Layout} {origin : BitVec width}
    {stored post : Array LoanStep} {loans later : Array ArgumentLoan}
    {index absent : Slot}
    {xs ys : List LoanStep}
    (checkedRun : Walk written env facts) (limits : Bounded slots facts)
    (countX : xs.length < 2^64) (countY : ys.length < 2^64)
    (space : stored.size + (pathRows ys).size + post.size < 2^64)
    (capacity : loans.size + 1 + later.size < 2^64)
    (allowed :
      let added := (store_loan stored loans index (pathRows ys) true elementMatchKind).2
      let records := added.2 ++ later
      let overlaps := fun (loan : ArgumentLoan) =>
        overlapFor (pathRows xs) (added.1 ++ post)
          (endpointOrder slots facts) loan.start absent (pathRows xs).size.toUInt64 loan.count
      firstFor records (readHit records overlaps index) 0 = none)
    {first second : List Op} {s t : State}
    (x : ∀ op ∈ first, Granted origin layout env absent xs op)
    (y : ∀ op ∈ second, Granted origin layout env absent ys op)
    (trace : Schedule first second s t) :
    t = ScopedMemory.run false second (ScopedMemory.run true first s) := by
  let added := (store_loan stored loans index (pathRows ys) true elementMatchKind).2
  let records := added.2 ++ later
  have fits : records.size < 2^64 := by
    simpa [records, added, emitted_store_loan, Nat.add_assoc] using capacity
  have row := registered_loan stored (pathRows ys) loans later index true elementMatchKind
  have separated := (match_read_accepted records _ index fits).mp allowed
    loans.size _ row rfl rfl rfl
  exact registered_serializable checkedRun limits countX countY space row separated x y trace


end Vesper.CutCorrespondence
