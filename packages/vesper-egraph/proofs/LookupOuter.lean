namespace Lookup.Vesper.InternerProof
open LookupEquations

/-- Inputs supplied by the other recognizers and the symbol table at the
two effect-checked joins. The count of diagnostics is carried by the loop. -/
structure LexerRun where
  src : Array UInt8
  profile : UInt8
  classify : Bool
  maxTok : UInt64
  maxDiag : UInt64
  other : Tokens → UInt64 → UInt8 × UInt64
  symbol : Tokens → UInt64 → UInt64 → UInt8 × UInt64 → UInt32 × Tokens

def attempt (r : LexerRun) (t : Tokens) (p d x : UInt64) (v : UInt8 × UInt64) :=
  attemptIR tagNone t p x v r.profile r.classify d r.maxTok r.maxDiag (r.symbol t p x v)

def tokenLimit : UInt8 := 1
def diagnosticLimit : UInt8 := 2

def rejectedTail (t : Tokens) (c : Bool) : Tokens :=
  let last := (t.kind.size.toUInt64 - 1).toNat
  { t with kind := t.kind.setIfInBounds last k_error
           sym := if c then t.sym.setIfInBounds last 0 else t.sym
           limited := true, limit_kind := tokenLimit }

def rejectedRow (t : Tokens) (p : UInt64) (c : Bool) : Tokens :=
  { tagNone (push_token t k_error p).2 c with limited := true, limit_kind := diagnosticLimit }

theorem attempt_exact (r : LexerRun) (t : Tokens) (p d x : UInt64) (v : UInt8 × UInt64) :
    let k := profile_kind v.1 r.profile x
    let u := committed t p k r.classify (r.symbol t p x v)
    attempt r t p d x v =
      if t.kind.size.toUInt64 ≥ r.maxTok then Sum.inl (rejectedTail t r.classify)
      else if k == k_error then
        if d ≥ r.maxDiag then Sum.inl (rejectedRow t p r.classify)
        else Sum.inr ((u, v.2), d+1)
      else Sum.inr ((u, v.2), d) := by
  intro k u
  unfold attempt attemptIR
  by_cases full : t.kind.size.toUInt64 ≥ r.maxTok
  · simp only [full, ite_true]
    cases r.classify <;> rfl
  simp only [full, ite_false]
  cases bad : profile_kind v.1 r.profile x == k_error
  · simp only [Bool.false_eq_true, ite_false]
    unfold u committed
    dsimp only [k]
    split <;> rfl
  · simp only [ite_true]
    split
    · cases r.classify <;> rfl
    · unfold u committed
      dsimp only [k]
      split <;> rfl

theorem attempt_write (r : LexerRun) (t : Tokens) (p d x : UInt64) (v : UInt8 × UInt64)
    (u : Tokens) (q e : UInt64) (ok : attempt r t p d x v = Sum.inr ((u,q),e)) :
    writeIR t p x v r.profile r.classify d r.maxTok r.maxDiag (r.symbol t p x v) = some (u,q) := by
  rw [attempt_exact] at ok
  apply (cursor_guards _ _ _ _ _ _ _ _ _ _ _ _).mpr
  simp only [beq_iff_eq] at ok
  split at ok
  · contradiction
  next h =>
    have room : t.kind.size.toUInt64 < r.maxTok := UInt64.not_le.mp h
    split at ok
    · split at ok
      · contradiction
      · cases ok
        exact ⟨room, fun _ => UInt64.not_le.mp (by assumption), rfl, rfl⟩
    next no =>
      cases ok
      exact ⟨room, fun hit => False.elim (no hit), rfl, rfl⟩

theorem rejection_columns (r : LexerRun) (t : Tokens) (p d x : UInt64) (v : UInt8 × UInt64)
    (u : Tokens) (failed : attempt r t p d x v = Sum.inl u)
    (cols : Columns t r.classify) (cap : t.kind.size ≤ r.maxTok.toNat) :
    u.limited = true ∧ Columns u r.classify ∧ u.kind.size ≤ r.maxTok.toNat := by
  rw [attempt_exact] at failed
  split at failed
  · cases failed
    refine ⟨rfl, ⟨?_, ?_⟩, ?_⟩
    · simp [rejectedTail, cols.offsets]
    · simp [rejectedTail, cols.symbols, apply_ite Array.size]
    · simpa [rejectedTail] using cap
  split at failed
  · split at failed
    · cases failed
      have bound := r.maxTok.toNat_lt
      have size : t.kind.size.toUInt64.toNat = t.kind.size := Nat.mod_eq_of_lt (by omega)
      have room : t.kind.size + 1 ≤ r.maxTok.toNat := by
        have room : t.kind.size.toUInt64 < r.maxTok := UInt64.not_le.mp (by assumption)
        rw [UInt64.lt_iff_toNat_lt, size] at room
        exact room
      have row : Appended t (rejectedRow t p r.classify) k_error p r.classify := by
        cases r.classify <;> exact ⟨rfl,rfl,0,fun _ => rfl,rfl⟩
      obtain ⟨aligned,n⟩ := columns_step cols row
      exact ⟨rfl, aligned, n ▸ room⟩
    · contradiction
  · contradiction

/-- One unfolding per visit to the outer loop head. Reaching either
budget sends the updated table through the same end block as normal EOF. -/
abbrev ScanInput := UInt64 → UInt8 × UInt64 → Option (Option (UInt64 × UInt8 × UInt64))

def lexRows (r : LexerRun) (get : ScanInput) : Nat → Tokens → UInt64 → UInt64 → Option Tokens
  | 0, _, _, _ => none
  | fuel + 1, t, p, d =>
    match get p (r.other t p) with
    | none => none
    | some none => some (finishIR r.src t r.classify)
    | some (some (x,v)) =>
      match attempt r t p d x v with
      | .inl u => some (finishIR r.src u r.classify)
      | .inr ((u,q),e) => lexRows r get fuel u q e

def directRead (r : LexerRun) : ScanInput := fun p v => some (readIR r.src p v)

structure LexerResult (r : LexerRun) (t : Tokens) (p : UInt64) (result : Tokens) : Prop where
  columns : Columns result r.classify
  cap : result.kind.size ≤ r.maxTok.toNat + 1
  eof : ∃ u, result = finishIR r.src u r.classify
  success : result.limited = false →
    Successful r.src r.profile r.classify r.maxTok r.maxDiag t p result

theorem finish_rows (r : LexerRun) (t : Tokens) (aligned : Columns t r.classify)
    (cap : t.kind.size ≤ r.maxTok.toNat) :
    let result := finishIR r.src t r.classify
    Columns result r.classify ∧ result.kind.size ≤ r.maxTok.toNat + 1 ∧
      result.limited = t.limited := by
  intro result
  obtain ⟨cols, n⟩ := columns_step aligned (cursor_eof r.src t r.classify)
  refine ⟨cols, n ▸ Nat.succ_le_succ cap, ?_⟩
  unfold result
  cases r.classify <;> rfl

theorem lex_rows_total (r : LexerRun) (fits : r.src.size < 2^32)
    (fuel : Nat) (t : Tokens) (p d : UInt64) (aligned : Columns t r.classify)
    (cap : t.kind.size ≤ r.maxTok.toNat) (enough : r.maxTok.toNat < fuel + t.kind.size) :
    ∃ result, (∀ n ≥ fuel, lexRows r (directRead r) n t p d = some result) ∧ LexerResult r t p result := by
  induction fuel generalizing t p d with
  | zero => omega
  | succ fuel ih =>
    have seen := (observed_exact r.src p (r.other t p) _ fits).mpr (Eq.refl _)
    cases read : readIR r.src p (r.other t p) with
    | none =>
      rw [read] at seen
      obtain ⟨cols, n, _⟩ := finish_rows r t aligned cap
      refine ⟨_, ?_, cols, n, ⟨t,rfl⟩, fun _ => .eof _ _ _ seen⟩
      rintro (_|n) bound
      · omega
      · simp only [lexRows, directRead, read]
    | some value =>
      obtain ⟨x, v⟩ := value
      rw [read] at seen
      cases step : attempt r t p d x v with
      | inl u =>
        obtain ⟨limited, sc, bound⟩ := rejection_columns r t p d x v u step aligned cap
        obtain ⟨cols, size, flag⟩ := finish_rows r u sc bound
        refine ⟨_, ?_, cols, size, ⟨u,rfl⟩, ?_⟩
        · rintro (_|n) h
          · omega
          · simp only [lexRows, directRead, read, step]
        · intro h
          simp [flag, limited] at h
      | inr next =>
        obtain ⟨⟨u,q⟩,e⟩ := next
        have stored := attempt_write r t p d x v u q e step
        obtain ⟨room, _, same, _⟩ := (cursor_guards _ _ _ _ _ _ _ _ _ _ _ _).mp stored
        have row := cursor_frame t p (profile_kind v.1 r.profile x) r.classify (r.symbol t p x v)
        rw [same] at row
        obtain ⟨cols,size⟩ := columns_step aligned row
        have width := r.maxTok.toNat_lt
        have size64 : t.kind.size.toUInt64.toNat = t.kind.size := Nat.mod_eq_of_lt (by omega)
        rw [UInt64.lt_iff_toNat_lt, size64] at room
        obtain ⟨out, settled, h⟩ := ih u q e cols (by omega) (by omega)
        refine ⟨out, ?_, h.columns, h.cap, h.eof, ?_⟩
        · rintro (_|n) hn
          · omega
          · simp only [lexRows, directRead, read, step]
            exact settled n (by omega)
        · exact fun ok => .step _ _ _ _ _ _ _ _ _ _ seen stored (h.success ok)

def lexTable (r : LexerRun) (d : UInt64) (fuel : Nat) :=
  let entry := initIR r.src r.classify
  lexRows r (directRead r) fuel entry.1 entry.2 d

theorem unlimited_writes {b : Array UInt8} {profile : UInt8} {c : Bool}
    {tokens diagnostics : UInt64} {t result : Tokens} {pos : UInt64}
    (run : Successful b profile c tokens diagnostics t pos result) :
    result.limited = t.limited := by
  induction run with
  | eof t p other stop => cases c <;> rfl
  | step t p other x pair d tag u q out read write rest ih =>
    obtain ⟨_, _, value, _⟩ := (cursor_guards ..).mp write
    rw [ih, ← value, committed, symbol_write]
    cases c <;> cases named_kind (profile_kind pair.1 profile x) <;> rfl

/-- The outer CFG has at most maxTok backedges. This holds even if
recognizers return repeated positions, or diagnostics start over budget. -/
theorem lex_table_total (r : LexerRun) (d : UInt64) (fits : r.src.size < 2^32) :
    ∃ result, (∀ fuel > r.maxTok.toNat, lexTable r d fuel = some result) ∧
      Columns result r.classify ∧ result.kind.size ≤ r.maxTok.toNat + 1 ∧
      (∃ u, result = finishIR r.src u r.classify) ∧
      (result.limited = false ↔
        Complete r.src r.profile r.classify r.maxTok r.maxDiag result) := by
  obtain ⟨cols, empty, _⟩ := entered r.src r.classify
  obtain ⟨result, run, facts⟩ := lex_rows_total r fits (r.maxTok.toNat + 1)
    (initIR r.src r.classify).1 (initIR r.src r.classify).2 d cols (by omega) (by omega)
  refine ⟨result, fun n h => run n h, facts.columns, facts.cap, facts.eof, facts.success, ?_⟩
  intro trace
  rw [unlimited_writes trace]
  cases r.classify
  · rfl
  · simp only [initIR, ite_true, tokens_new, «$block_tokens_new_0»]
    split <;> rename_i h
    · rw [h]
      rfl
    · rw [Bool.eq_false_iff.mpr h]
      rfl

theorem lex_table_read (r : LexerRun) (d : UInt64) (fits : r.src.size < 2^32)
    {result : Tokens} {fuel : Nat} (depth : r.maxTok.toNat < fuel)
    (run : lexTable r d fuel = some result) (ok : result.limited = false)
    (map : Array UInt32) (i : UInt64) (index : i.toNat + 1 < result.kind.size) :
    let p := token_start result i
    p.toNat < r.src.size ∧
    Visits r.src r.profile r.classify r.maxTok r.maxDiag i.toNat p
      (initIR r.src r.classify).1 0 result ∧
    ∀ k, OperatorAt r.src p k → token_kind result i = k ∧
      token_name result map i = TokenName.TokenSourceRange p (p+2) := by
  obtain ⟨out, settles, _, _, _, exactRun⟩ := lex_table_total r d fits
  rw [settles fuel depth] at run
  cases run
  have trace := exactRun.mp ok
  obtain ⟨bound, visited⟩ := cursor_reached fits trace i index
  exact ⟨bound, visited, fun _ op => completed_row op trace map i index rfl⟩

def scanWidth : UInt64 := 8

def asRead (r : LexerRun) (base : Reader) (n : Nat) : ScanInput := fun p v =>
  some (sourceIR r.src p v
    (openW (openR (readLoop base n)) r.src p scanWidth)
    (openB (openW (openR (readLoop base n))) r.src))

noncomputable def fuelRead (r : LexerRun) (n : Nat) : ScanInput := fun p v => do
  let header ← «shebang_offset$fuel» n r.src
  if p ≥ r.src.size.toUInt64 then pure none else
    let x ← «word_at$fuel» n r.src p scanWidth
    pure (sourceIR r.src p v x header)

theorem transport_rows (r : LexerRun) (selector : Tokens → UInt64 → UInt8 × UInt64) (read : Nat → ScanInput)
    (agree : ∀ t p, Settles (fun n => read n p (r.other t p)) (readIR r.src p (selector t p)))
    (fuel : Nat) (t : Tokens) (p d : UInt64) (out : Tokens)
    (run : lexRows { r with other := selector } (directRead r) fuel t p d = some out) :
    ∃ bound, ∀ n ≥ bound, ∀ depth ≥ fuel, lexRows r (read n) depth t p d = some out := by
  induction fuel generalizing t p d with
  | zero => simp [lexRows] at run
  | succ fuel ih =>
    obtain ⟨a, fetched⟩ := agree t p
    simp only [lexRows, directRead] at run
    cases row : readIR r.src p (selector t p) with
    | none =>
      rw [row] at run
      refine ⟨a, fun n h => ?_⟩
      rintro (_|m) depth
      · omega
      · simp only [lexRows, fetched n h, row]
        exact run
    | some pair =>
      obtain ⟨x,v⟩ := pair
      rw [row] at run
      have same : attempt { r with other := selector } t p d x v = attempt r t p d x v := rfl
      simp only [same] at run
      cases step : attempt r t p d x v with
      | inl u =>
        simp only [step] at run
        refine ⟨a, fun n h => ?_⟩
        rintro (_|m) depth
        · omega
        · simp only [lexRows, fetched n h, row, step]
          exact run
      | inr next =>
        obtain ⟨⟨u,q⟩,e⟩ := next
        simp only [step] at run
        obtain ⟨b, rest⟩ := ih u q e run
        refine ⟨max a b, fun n h => ?_⟩
        rintro (_|m) depth
        · omega
        · simp only [lexRows, fetched n (by omega), row, step]
          exact rest n (by omega) m (by omega)
theorem transfer_rows (r : LexerRun) (read : Nat → ScanInput)
    (agree : ∀ p v, Settles (fun n => read n p v) (readIR r.src p v))
    (fuel : Nat) (t : Tokens) (p d : UInt64) (out : Tokens)
    (run : lexRows r (directRead r) fuel t p d = some out) :
    ∃ bound, ∀ n ≥ bound, ∀ depth ≥ fuel, lexRows r (read n) depth t p d = some out := by
  exact transport_rows r r.other read (fun t p => agree p (r.other t p)) fuel t p d out run

theorem lex_table_exact (r : LexerRun) (base : Reader) (d : UInt64) (fits : r.src.size < 2^32) :
    let entry := initIR r.src r.classify
    ∃ out bound, (∀ n ≥ bound, ∀ depth > r.maxTok.toNat,
      lexTable r d depth = some out ∧
      lexRows r (asRead r base n) depth entry.1 entry.2 d = some out ∧
      lexRows r (fuelRead r n) depth entry.1 entry.2 d = some out) ∧
      Columns out r.classify ∧ out.kind.size ≤ r.maxTok.toNat + 1 ∧
      (out.limited = false ↔ Complete r.src r.profile r.classify r.maxTok r.maxDiag out) := by
  intro entry
  obtain ⟨out,run,cols,size,_,ok⟩ := lex_table_total r d fits
  have agree := fun p v => (observed_exact r.src p v _ fits).mpr (Eq.refl _) base
  have eq := run (r.maxTok.toNat + 1) (by omega)
  obtain ⟨a,exec⟩ := transfer_rows r (asRead r base) (fun p v => (agree p v).1) _ _ _ _ out eq
  obtain ⟨b,fuel⟩ := transfer_rows r (fuelRead r) (fun p v => (agree p v).2) _ _ _ _ out eq
  exact ⟨out, max a b, fun n hn m hm =>
    ⟨run m hm, exec n (by omega) m hm, fuel n (by omega) m hm⟩, cols, size, ok⟩

end Lookup.Vesper.InternerProof
