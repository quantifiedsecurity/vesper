namespace Vesper.CutCorrespondence
open ScopedMemory

def literalTag : UInt8 := 1
def nameTag : UInt8 := 2
def fieldTag : UInt8 := 5
def indexTag : UInt8 := 6
def binaryTag : UInt8 := 8
def integerCode : Slot := 0

def symbol (x : Slot) : UInt32 := x.toUInt32

def missingLink (absent : Slot) : PlaceLink :=
  ⟨absent, absent, symbol absent, false⟩

theorem emitted_place_link (rows : Array Ex) (id absent : Slot) :
    place_link rows id absent =
      match rows[id.toNat]? with
      | some row =>
        if row.kind = fieldTag ∨ row.kind = indexTag then
          ⟨row.a, row.b, symbol absent, row.kind == fieldTag⟩
        else if row.kind = nameTag then ⟨absent, absent, symbol row.a, false⟩
        else missingLink absent
      | none => missingLink absent := by
  have narrow (x : Slot) : UInt32.ofInt ↑x.toNat = x.toUInt32 := by
    simp [UInt32.ofInt, ← UInt32.toNat_inj]
    omega
  cases h : rows[id.toNat]? <;>
    simp [place_link, narrow, missingLink, symbol, h, nameTag, fieldTag, indexTag, Id.run, pure]
  grind

theorem emitted_loan_field (name : UInt32) (absent : Slot) :
    loan_field name absent = ⟨fieldKind, name.toUInt64, 0, absent, absent⟩ := by
  have := name.toNat_lt
  simp [loan_field, fieldKind, Id.run, pure, UInt64.ofInt, ← UInt64.toNat_inj]
  omega

def literalAt (rows : Array Ex) (id absent : Slot) : Slot :=
  match rows[id.toNat]? with
  | some row =>
    if row.kind = literalTag ∧ row.a = integerCode ∧ row.c = 0 then row.b else absent
  | none => absent

theorem emitted_literal_index (rows : Array Ex) (id absent : Slot) :
    literal_index rows id absent = literalAt rows id absent := by
  cases h : rows[id.toNat]? <;>
    simp [literal_index, literalAt, literalTag, integerCode, h, Id.run, pure]
  grind

def unknownPosition (absent : Slot) : LoanStep :=
  ⟨unknownKind, 0, 0, absent, absent⟩

def position (rows : Array Ex) (id : Slot) (range : Bool) (startName endName absent : Slot) : LoanStep :=
  match rows[id.toNat]? with
  | some row =>
    if row.kind = binaryTag ∧ range then
      let lo := literalAt rows row.b absent
      let hi := literalAt rows row.c absent
      if lo < hi ∧ hi ≠ absent then ⟨sliceKind, lo, hi, absent, absent⟩
      else if startName ≠ absent ∨ endName ≠ absent then ⟨namedKind, lo, hi, startName, endName⟩
      else unknownPosition absent
    else
      let i := literalAt rows id absent
      if i ≠ absent then ⟨elementKind, i, i+1, absent, absent⟩
      else unknownPosition absent
  | none => unknownPosition absent

theorem emitted_loan_position (rows : Array Ex) (id : Slot) (range : Bool)
    (startName endName absent : Slot) :
    loan_position rows id range startName endName absent =
    position rows id range startName endName absent := by
  cases h : rows[id.toNat]? <;>
    simp [loan_position, position, unknownPosition, h, binaryTag, sliceKind, namedKind,
      unknownKind, elementKind, emitted_literal_index, Id.run, pure]
  grind

def resolvedSteps (links : Array PlaceLink) (resolve : Slot → LoanStep) (absent : Slot) :=
  links.map fun link => if link.field then loan_field (symbol link.operand) absent else resolve link.operand

theorem missing_position (positions : Array LoanStep) (link : PlaceLink)
    (i absent : Slot) (indexed : link.field = false) (missing : positions[i.toNat]? = none) :
    read_link positions link i absent = ⟨unknownKind, 0, 0, absent, absent⟩ := by
  simp [read_link, indexed, missing, unknownKind, Id.run, pure]

theorem emitted_read_link (links : Array PlaceLink) (resolve : Slot → LoanStep)
    (link : PlaceLink) (i absent : Slot) (row : links[i.toNat]? = some link) :
    read_link (resolvedSteps links resolve absent) link i absent =
      if link.field then ⟨fieldKind, (symbol link.operand).toUInt64, 0, absent, absent⟩
      else resolve link.operand := by
  have narrow (x : Slot) : UInt32.ofInt ↑x.toNat = x.toUInt32 := by
    simp [UInt32.ofInt, ← UInt32.toNat_inj]
    omega
  cases h : link.field <;> simp [read_link, resolvedSteps, row, h, narrow, symbol, emitted_loan_field, Id.run, pure]

/-- Links are collected outermost first, with a budget of one visit per
expression. Exhaustion includes a cycle and cannot produce a binding. -/
def collect (rows : Array Ex) (absent : Slot) : Nat → Slot → UInt32 × List PlaceLink
  | 0, _ => (symbol absent, [])
  | n + 1, id =>
    let link := place_link rows id absent
    if link.parent = absent then (link.root, [])
    else
      let rest := collect rows absent n link.parent
      (rest.1, link :: rest.2)

-- Both emitted loops have five CFG blocks per iteration, three exit
-- blocks, and two entry blocks for the function and the initial jump.
abbrev chainBlocks : Nat := 5
abbrev chainExit : Nat := 3
abbrev chainEntry : Nat := 2
def chainFuel (n : Nat) := chainBlocks * n + chainExit + chainEntry

variable {m : Type → Type} [Monad m] [VesperDiverge m]

theorem collect_loop (rows : Array Ex) (absent : Slot) (budget id : Slot)
    (links : Array PlaceLink) (fuel : Nat) (n : Nat) (size : budget.toNat = n) :
    let found := collect rows absent n id
    «$block_loan_chain_1$fuel» (m := m) fuel id budget absent links rows =
      if chainBlocks * found.2.length + chainExit ≤ fuel
      then pure (found.1, links ++ found.2.toArray)
      else VesperDiverge.diverge := by
  have narrow (x : Slot) : UInt32.ofInt ↑x.toNat = x.toUInt32 := by
    simp [UInt32.ofInt, ← UInt32.toNat_inj]
    omega
  induction n generalizing links fuel id budget with
  | zero =>
    have zero : budget = 0 := UInt64.toNat_inj.mp size
    match fuel with
    | 0 | 1 | 2 | _ + 3 =>
      simp [chainBlocks, chainExit, collect, zero, narrow, symbol,
        «$block_loan_chain_1$fuel», «$block_loan_chain_4$fuel», «$block_loan_chain_2$fuel»]
  | succ n ih =>
    have pos : 0 < budget := UInt64.lt_iff_toNat_lt.mpr (by simp [size])
    have dec : (budget - 1).toNat = n := by
      rw [UInt64.toNat_sub_of_le budget 1 (UInt64.le_iff_toNat_le.mpr (by simp [size]))]
      simp [size]
    by_cases stop : (place_link rows id absent).parent = absent
    · match fuel with
      | 0 | 1 | 2 | _ + 3 =>
        simp [chainBlocks, chainExit, collect, stop, pos, «$block_loan_chain_1$fuel»,
          «$block_loan_chain_3$fuel», «$block_loan_chain_6$fuel»]
    · match fuel with
      | 0 | 1 | 2 | 3 | 4 =>
        simp [chainBlocks, chainExit, collect, stop, pos, «$block_loan_chain_1$fuel»,
          «$block_loan_chain_3$fuel», «$block_loan_chain_7$fuel», «$block_loan_chain_8$fuel»,
          «$block_loan_chain_5$fuel»] <;> intro <;> omega
      | f + 5 =>
        simp [chainBlocks, chainExit, collect, stop, pos, «$block_loan_chain_1$fuel»,
          «$block_loan_chain_3$fuel», «$block_loan_chain_7$fuel», «$block_loan_chain_8$fuel»,
          «$block_loan_chain_5$fuel», ih _ _ _ _ dec]
        split <;> split <;> first | omega | rfl

theorem emitted_loan_chain (rows : Array Ex) (absent id : Slot)
    (fits : rows.size < 2^64) (fuel : Nat) :
    let found := collect rows absent rows.size id
    «loan_chain$fuel» (m := m) fuel rows id absent #[] =
      if chainFuel found.2.length ≤ fuel then pure (found.1, found.2.toArray)
      else VesperDiverge.diverge := by
  have n : rows.size.toUInt64.toNat = rows.size := by simp [Nat.mod_eq_of_lt fits]
  match fuel with
  | 0 | 1 | _ + 2 =>
    simp [«loan_chain$fuel», «$block_loan_chain_0$fuel»,
      collect_loop rows absent rows.size.toUInt64 id #[] _ rows.size n,
      chainFuel, chainEntry]

theorem apply_loop (links : Array PlaceLink) (resolve : Slot → LoanStep) (absent : Slot)
    (xs : List PlaceLink) (tail : List PlaceLink) (path : Array LoanStep)
    (seq : links.toList = xs.reverse ++ tail)
    (i : Slot) (size : i.toNat = xs.length) (fuel : Nat) :
    «$block_apply_chain_1$fuel» (m := m) fuel i absent links path (resolvedSteps links resolve absent) =
      if chainBlocks * xs.length + chainExit ≤ fuel then
        pure ((), (xs.map (fun link => if link.field then loan_field (symbol link.operand) absent else resolve link.operand)).foldl pushStep path)
      else VesperDiverge.diverge := by
  induction xs generalizing i path tail fuel with
  | nil =>
    have zero : i = 0 := UInt64.toNat_inj.mp size
    match fuel with
    | 0 | 1 | 2 | _ + 3 =>
      simp [chainBlocks, chainExit, zero, «$block_apply_chain_1$fuel»,
        «$block_apply_chain_4$fuel», «$block_apply_chain_2$fuel»]
  | cons x xs ih =>
    have pos : 0 < i := UInt64.lt_iff_toNat_lt.mpr (by simp [size])
    have dec : (i - 1).toNat = xs.length := by
      rw [UInt64.toNat_sub_of_le i 1 (UInt64.le_iff_toNat_le.mpr (by simp [size]))]
      simp [size]
    have seq' : links.toList = xs.reverse ++ x :: tail := by simpa using seq
    have row : links[(i - 1).toNat]? = some x := by
      rw [← Array.getElem?_toList, dec, seq', List.getElem?_append_right (by simp)]
      simp
    have read := emitted_read_link links resolve x (i-1) absent row
    rw [← emitted_loan_field] at read
    match fuel with
    | 0 | 1 | 2 | 3 | 4 =>
      simp [chainBlocks, chainExit, row, pos, «$block_apply_chain_1$fuel»,
        «$block_apply_chain_3$fuel», «$block_apply_chain_7$fuel», «$block_apply_chain_6$fuel»,
        «$block_apply_chain_5$fuel»] <;> intro <;> omega
    | f + 5 =>
      simp [chainBlocks, chainExit, row, pos, «$block_apply_chain_1$fuel»,
        «$block_apply_chain_3$fuel», «$block_apply_chain_7$fuel», «$block_apply_chain_6$fuel»,
        «$block_apply_chain_5$fuel», ih _ _ seq' (i-1) dec, pushStep, read]
      split <;> split <;> first | omega | rfl | (split <;> first | omega | rfl)

theorem emitted_apply_chain (xs : List PlaceLink) (resolve : Slot → LoanStep) (absent : Slot)
    (fits : xs.length < 2^64) (fuel : Nat) :
    «apply_chain$fuel» (m := m) fuel xs.toArray (resolvedSteps xs.toArray resolve absent) absent #[] =
      if chainFuel xs.length ≤ fuel then
        pure ((), pathRows (xs.reverse.map (fun link => if link.field then loan_field (symbol link.operand) absent else resolve link.operand)))
      else VesperDiverge.diverge := by
  have len : xs.length.toUInt64.toNat = xs.reverse.length := by simp [Nat.mod_eq_of_lt fits]
  have loop := apply_loop (m := m) xs.toArray resolve absent xs.reverse [] #[] (by simp) _ len
  match fuel with
  | 0 | 1 | _ + 2 =>
    simp [«apply_chain$fuel», «$block_apply_chain_0$fuel», loop, pathRows, chainFuel, chainEntry]

inductive SourcePath (rows : Array Ex) (absent : Slot) :
    Slot → UInt32 → List PlaceLink → Prop
  | base {id : Slot} {row : Ex}
      (atRow : rows[id.toNat]? = some row) (name : row.kind = nameTag) :
      SourcePath rows absent id (symbol row.a) []
  | project {id : Slot} {row : Ex} {root : UInt32} {links : List PlaceLink}
      (atRow : rows[id.toNat]? = some row)
      (kind : row.kind = fieldTag ∨ row.kind = indexTag)
      (parent : row.a ≠ absent)
      (base : SourcePath rows absent row.a root links) :
      SourcePath rows absent id root
        (⟨row.a, row.b, symbol absent, row.kind == fieldTag⟩ :: links)

/-- A reported name has an actual chain of projections to that name in the
supplied AST. No acyclicity or ordering of expression ids is assumed. -/
theorem collected_source (rows : Array Ex) (absent : Slot) (n : Nat) (id : Slot)
    (named : (collect rows absent n id).1 ≠ symbol absent) :
    SourcePath rows absent id (collect rows absent n id).1 (collect rows absent n id).2 ∧
      (collect rows absent n id).2.length < n := by
  induction n generalizing id with
  | zero => simp [collect] at named
  | succ n ih =>
    cases h : rows[id.toNat]? with
    | none => simp [collect, emitted_place_link, h, missingLink] at named
    | some row =>
      by_cases step : row.kind = fieldTag ∨ row.kind = indexTag
      · by_cases bad : row.a = absent
        · simp [collect, emitted_place_link, h, step, bad] at named
        simp [collect, emitted_place_link, h, step, bad] at named ⊢
        obtain ⟨base, length⟩ := ih _ named
        exact ⟨.project h step bad base, length⟩
      · by_cases base : row.kind = nameTag
        · simp [collect, emitted_place_link, h, base, fieldTag, indexTag, nameTag]
          exact .base h base
        simp [collect, emitted_place_link, h, step, base, missingLink] at named

theorem source_complete {rows : Array Ex} {absent id : Slot} {root : UInt32}
    {links : List PlaceLink} (source : SourcePath rows absent id root links)
    (n : Nat) (room : links.length < n) : collect rows absent n id = (root, links) := by
  induction source generalizing n with
  | base atRow name =>
    cases n with
    | zero => omega
    | succ n =>
      simp [collect, emitted_place_link, atRow, name, fieldTag, indexTag, nameTag]
  | project atRow kind parent _ ih =>
    cases n with
    | zero => omega
    | succ n =>
      simp [collect, emitted_place_link, atRow, kind, parent, ih n (by simpa using room)]

def indexPosition (rows : Array Ex) (isRange : UInt32 → Bool)
    (bound : Slot → Slot) (id absent : Slot) : LoanStep :=
  match rows[id.toNat]? with
  | some row =>
    if row.kind = binaryTag ∧ isRange (symbol row.a) then
      position rows id true (bound row.b) (bound row.c) absent
    else position rows id false absent absent absent
  | none => unknownPosition absent

def resolvedIndex (rows : Array Ex) (isRange : UInt32 → Bool) (bound : Slot → Slot)
    (id absent : Slot) :=
  match rows[id.toNat]? with
  | some row => index_link rows (isRange (symbol row.a)) (bound row.b) (bound row.c) id absent
  | none => index_link rows false absent absent id absent

theorem emitted_index_link (rows : Array Ex) (isRange : UInt32 → Bool)
    (bound : Slot → Slot) (id absent : Slot) :
    resolvedIndex rows isRange bound id absent = indexPosition rows isRange bound id absent := by
  cases h : rows[id.toNat]? with
  | none => simp [resolvedIndex, index_link, indexPosition, emitted_loan_position, position, h, Id.run, pure]
  | some row =>
    simp [resolvedIndex, index_link, indexPosition, emitted_loan_position, h, binaryTag, symbol, Id.run, pure]
    grind

def projectionOf (rows : Array Ex) (isRange : UInt32 → Bool) (bound : Slot → Slot)
    (absent : Slot) (link : PlaceLink) : LoanStep :=
  if link.field then ⟨fieldKind, (symbol link.operand).toUInt64, 0, absent, absent⟩
  else indexPosition rows isRange bound link.operand absent

def sourceSteps (rows : Array Ex) (isRange : UInt32 → Bool) (bound : Slot → Slot)
    (absent : Slot) (links : List PlaceLink) :=
  links.reverse.map (projectionOf rows isRange bound absent)

noncomputable def buildPath (rows : Array Ex) (isRange : UInt32 → Bool) (bound : Slot → Slot)
    (id absent : Slot) (fuel : Nat) : Option (UInt32 × Array LoanStep) := do
  let (root, links) ← «loan_chain$fuel» fuel rows id absent #[]
  let resolve := fun arg => resolvedIndex rows isRange bound arg absent
  let (_, path) ← «apply_chain$fuel» fuel links (resolvedSteps links resolve absent) absent #[]
  pure (root, path)

theorem collect_size (rows : Array Ex) (absent : Slot) (n : Nat) (id : Slot) :
    (collect rows absent n id).2.length ≤ n := by
  induction n generalizing id with
  | zero => simp [collect]
  | succ n ih =>
    simp only [collect]
    split
    · simp
    · simpa using ih _

theorem source_result (rows : Array Ex) (isRange : UInt32 → Bool) (bound : Slot → Slot)
    (id absent : Slot) (fits : rows.size < 2^64) (fuel : Nat) :
    let found := collect rows absent rows.size id
    buildPath rows isRange bound id absent fuel =
      if chainFuel found.2.length ≤ fuel then
        some (found.1, pathRows (sourceSteps rows isRange bound absent found.2))
      else none := by
  have length := Nat.lt_of_le_of_lt (collect_size rows absent rows.size id) fits
  simp only [buildPath, emitted_loan_chain rows absent id fits]
  split
  · rename_i enough
    simp [emitted_apply_chain _ _ _ length, enough, sourceSteps,
      emitted_loan_field, emitted_index_link]
    rfl
  · rfl

theorem source_path (rows : Array Ex) (isRange : UInt32 → Bool) (bound : Slot → Slot)
    (id absent : Slot) (fits : rows.size < 2^64) (fuel : Nat)
    (root : UInt32) (path : Array LoanStep) (named : root ≠ symbol absent) :
    buildPath rows isRange bound id absent fuel = some (root, path) ↔
    ∃ links, SourcePath rows absent id root links ∧ links.length < rows.size ∧
      chainFuel links.length ≤ fuel ∧ path = pathRows (sourceSteps rows isRange bound absent links) := by
  rw [source_result rows isRange bound id absent fits]
  constructor
  · split
    · rename_i enough
      intro result
      cases result
      obtain ⟨source, len⟩ := collected_source rows absent rows.size id named
      exact ⟨_, source, len, enough, rfl⟩
    · simp
  · rintro ⟨links, source, len, enough, rfl⟩
    simp [source_complete source rows.size len, enough]

/-- The path arrays and their sizes now come from the emitted traversal of
two expressions with the same name. Binding resolution, completeness of
writes and the mapping of source paths to granted byte accesses remain
premises. -/
theorem source_serializable {written : Slot → Bool} {env : Env}
    {facts : List Edge} {slots width : Nat}
    {layout : Layout} {origin : BitVec width}
    {stored post : Array LoanStep} {loans later : Array ArgumentLoan}
    {index absent marker : Slot} {exclusive priorExclusive : Bool} {kind : UInt8}
    {rows : Array Ex} {isRange : UInt32 → Bool} {bound : Slot → Slot}
    {root : UInt32} {left right : Slot} {lhs rhs : Array LoanStep}
    {fuel : Nat} (fits : rows.size < 2^64) (named : root ≠ symbol absent)
    (sourceX : buildPath rows isRange bound left absent fuel = some (root, lhs))
    (sourceY : buildPath rows isRange bound right absent fuel = some (root, rhs))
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
  obtain ⟨xs, leftPath, lenX, _, rfl⟩ :=
    (source_path rows isRange bound left absent fits fuel root lhs named).mp sourceX
  obtain ⟨ys, rightPath, lenY, _, rfl⟩ :=
    (source_path rows isRange bound right absent fits fuel root rhs named).mp sourceY
  exact checked_serializable checkedRun limits
    (by simpa [sourceSteps] using Nat.lt_trans lenX fits)
    (by simpa [sourceSteps] using Nat.lt_trans lenY fits)
    space capacity included writer allowed (x xs leftPath) (y ys rightPath) trace

end Vesper.CutCorrespondence
