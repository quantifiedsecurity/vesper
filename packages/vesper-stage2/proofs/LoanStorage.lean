namespace Vesper.CutCorrespondence
open ScopedMemory

theorem emitted_store_loan (stored : Array LoanStep) (loans : Array ArgumentLoan)
    (index : Slot) (path : Array LoanStep) (exclusive : Bool) (kind : UInt8) :
    store_loan stored loans index path exclusive kind =
      ((), stored ++ path, loans.push ⟨index, stored.size.toUInt64, path.size.toUInt64, exclusive, kind⟩) := by
  rfl

theorem emitted_push_projection (path : Array LoanStep) (step : LoanStep)
    (fits : path.size < 2^64) :
    (push_projection path step).2.toList = pushProjection path.toList step := by
  cases h : path.toList.reverse with
  | nil =>
    have : path = #[] := by apply Array.toList_inj.mp; simpa using h
    subst path
    rfl
  | cons view rest =>
    have eq : path = rest.reverse.toArray.push view := by
      apply Array.toList_inj.mp
      rw [← List.reverse_reverse path.toList, h]
      simp
    subst path
    simp at fits
    have safe : rest.length < 2^64 := by omega
    cases composed : compose_projection view step <;>
      simp [push_projection, pushProjection, composed, Id.run, pure, bind,
        Nat.mod_eq_of_lt safe]

theorem push_bound (prior : List LoanStep) (step : LoanStep) :
    (pushProjection prior step).length ≤ prior.length + 1 := by
  unfold pushProjection
  cases h : prior.reverse with
  | nil => simp
  | cons view rest =>
    have len := congrArg List.length h
    simp at len
    simp only
    cases compose_projection view step <;> simp <;> omega

def pushStep (path : Array LoanStep) (step : LoanStep) :=
  (push_projection path step).2

theorem emitted_path (path : Array LoanStep) (steps : List LoanStep)
    (fits : path.size + steps.length < 2^64) :
    (steps.foldl pushStep path).toList = steps.foldl pushProjection path.toList ∧
    (steps.foldl pushStep path).size ≤ path.size + steps.length := by
  induction steps generalizing path with
  | nil => simp
  | cons step tail ih =>
    simp only [List.length_cons] at fits
    have eq : (pushStep path step).toList = pushProjection path.toList step :=
      emitted_push_projection path step (by omega)
    have count := push_bound path.toList step
    rw [← eq] at count
    simp at count
    have ⟨xs, len⟩ := ih (pushStep path step) (by omega)
    constructor
    · simp only [List.foldl_cons, xs, eq]
    · simp only [List.foldl_cons, List.length_cons]
      omega

def pathRows (xs : List LoanStep) := xs.foldl pushStep #[]

theorem path_rows (xs : List LoanStep) (fits : xs.length < 2^64) :
    (pathRows xs).toList = xs.foldl pushProjection [] ∧ (pathRows xs).size < 2^64 := by
  have ⟨eq, len⟩ := emitted_path #[] xs (by simpa)
  simp at len eq
  exact ⟨eq, Nat.lt_of_le_of_lt len fits⟩

variable {stored post : Array LoanStep} {loans later : Array ArgumentLoan}
  {index absent : Slot} {exclusive : Bool} {kind : UInt8} {xs ys : List LoanStep}

theorem registered_loan (stored path : Array LoanStep) (loans later : Array ArgumentLoan)
    (index : Slot) (exclusive : Bool) (kind : UInt8) :
    ((store_loan stored loans index path exclusive kind).2.2 ++ later)[loans.size]? =
      some ⟨index, stored.size.toUInt64, path.size.toUInt64, exclusive, kind⟩ := by
  rw [emitted_store_loan]
  simp only
  rw [Array.getElem?_append_left (by simp), Array.getElem?_push_size]

theorem registered_overlap {order : Slot → Slot → Bool} {loan : ArgumentLoan}
    (countX : xs.length < 2^64) (countY : ys.length < 2^64)
    (space : stored.size + (pathRows ys).size + post.size < 2^64)
    (row : ((store_loan stored loans index (pathRows ys) exclusive kind).2.2 ++ later)[loans.size]? =
      some loan) :
    overlapFor (pathRows xs)
      ((store_loan stored loans index (pathRows ys) exclusive kind).2.1 ++ post)
      order loan.start absent (pathRows xs).size.toUInt64 loan.count = false ↔
        apart order absent (xs.foldl pushProjection []) (ys.foldl pushProjection []) := by
  rw [registered_loan] at row
  cases Option.some.inj row
  rw [emitted_store_loan]
  have ⟨left, bx⟩ := path_rows xs countX
  have ⟨right, bys⟩ := path_rows ys countY
  have small : stored.size < 2^64 := by omega
  apply packed_overlap (pre := stored.toList) (post := post.toList)
  · simpa [Nat.add_assoc] using space
  · exact left
  · simp [right]
  · simp [Nat.mod_eq_of_lt bx]
  · simp [Nat.mod_eq_of_lt small]
  · simp [Nat.mod_eq_of_lt bys, ← right]

theorem registered_serializable {written : Slot → Bool} {env : Env}
    {facts : List Edge} {slots width : Nat}
    {layout : Layout} {origin : BitVec width} {loan : ArgumentLoan}
    (checkedRun : Walk written env facts) (limits : Bounded slots facts)
    (countX : xs.length < 2^64) (countY : ys.length < 2^64)
    (space : stored.size + (pathRows ys).size + post.size < 2^64)
    (row : ((store_loan stored loans index (pathRows ys) exclusive kind).2.2 ++ later)[loans.size]? =
      some loan)
    (allowed : overlapFor (pathRows xs)
      ((store_loan stored loans index (pathRows ys) exclusive kind).2.1 ++ post)
      (endpointOrder slots facts) loan.start absent (pathRows xs).size.toUInt64 loan.count = false)
    {first second : List Op} {s t : State}
    (x : ∀ op ∈ first, Granted origin layout env absent xs op)
    (y : ∀ op ∈ second, Granted origin layout env absent ys op)
    (trace : Schedule first second s t) :
    t = ScopedMemory.run false second (ScopedMemory.run true first s) :=
  projected_serializable checkedRun limits
    ((registered_overlap countX countY space row).mp allowed) x y trace

end Vesper.CutCorrespondence
