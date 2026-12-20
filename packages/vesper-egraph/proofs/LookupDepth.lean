namespace Lookup.Vesper.InternerProof
open LookupEquations

abbrev LabelPass := UInt64 → UInt8 → Diags → UInt64 → Array UInt8 → UInt64 → Unit × Diags

def labelLoop (base : LabelPass) : Nat → LabelPass
  | 0 => base
  | n+1 => openl4 openl3 (labelLoop base n)

def widened (i : UInt32) := UInt64.ofInt (Int.ofNat i.toNat)

def trimLabel (d : Diags) (i : UInt64) (l : DiagnosticLabel) : Diags :=
  { d with labels := d.labels.extract 0 i.toNat
           label_text := d.label_text.extract 0 (widened l.at).toNat }

def labelStep (last : UInt64) (d : Diags) : Option Diags :=
  let n := d.labels.size.toUInt64
  if !(n == 0) then
    match d.labels[(n-1).toNat]? with
    | none => none
    | some l => if widened l.diagnostic < last then none else some (trimLabel d (n-1) l)
  else none

def labelStepCost := 7

theorem label_step (base : LabelPass) (n : Nat) (last : UInt64)
    (code : UInt8) (d : Diags) (a b : UInt64) (m : Array UInt8) :
    labelLoop base (n+1) last code d b m a =
      (match labelStep last d with
       | none => diag_push d code a b m
       | some u => labelLoop base n last code u b m a) ∧
    «$block_diag_push_limit_4$fuel» (m := Option) (n+labelStepCost) last code d b m a =
      (match labelStep last d with
       | none => some (diag_push d code a b m)
       | some u => «$block_diag_push_limit_4$fuel» n last code u b m a) := by
  rw [labelLoop]
  simp only [openl4, openl3, labelStep, widened, trimLabel, labelStepCost,
    «$block_diag_push_limit_4$fuel», «$block_diag_push_limit_6$fuel», «$block_diag_push_limit_7$fuel», «$block_diag_push_limit_5$fuel»,
    «$block_diag_push_limit_3$fuel», «$block_diag_push_limit_11$fuel», «$block_diag_push_limit_10$fuel»,
    «$block_diag_push_limit_12$fuel», «$block_diag_push_limit_13$fuel», «$block_diag_push_limit_14$fuel»,
    «$block_diag_push_limit_9$fuel», «$block_diag_push_limit_8$fuel», diag_push, «$block_diag_push_0», Id.run, pure]
  split
  · cases d.labels[(d.labels.size.toUInt64 - 1).toNat]? with
    | none => exact ⟨rfl,rfl⟩
    | some l =>
      by_cases h : UInt64.ofInt (Int.ofNat l.diagnostic.toNat) < last <;>
        simp only [h, decide_true, decide_false, Bool.false_eq_true, ite_true, ite_false] <;>
        exact ⟨trivial, trivial⟩
  · exact ⟨rfl,rfl⟩

theorem label_progress (last : UInt64) (d u : Diags) (step : labelStep last d = some u) :
    u.labels.size < d.labels.size ∧
    u.code = d.code ∧ u.start = d.start ∧ u.end = d.end ∧ u.at = d.at ∧ u.text = d.text := by
  unfold labelStep at step
  dsimp only at step
  split at step
  · split at step
    · contradiction
    next l eq =>
      split at step
      · contradiction
      cases step
      refine ⟨?_,rfl,rfl,rfl,rfl,rfl⟩
      have live := Array.getElem?_eq_some_iff.mp eq
      simp only [trimLabel, Array.size_extract, Nat.sub_zero]
      exact Nat.lt_of_le_of_lt (Nat.min_le_left _ _) live.choose
  · contradiction

inductive Cleared (last : UInt64) : Diags → Diags → Prop where
  | stop (d) (done : labelStep last d = none) : Cleared last d d
  | step (d u out) (pop : labelStep last d = some u) (rest : Cleared last u out) : Cleared last d out

theorem labels_clear (last : UInt64) (d : Diags) : ∃ out, Cleared last d out := by
  cases h : labelStep last d with
  | none => exact ⟨d,.stop d h⟩
  | some u =>
    obtain ⟨out, rest⟩ := labels_clear last u
    exact ⟨out,.step d u out h rest⟩
termination_by d.labels.size
decreasing_by exact (label_progress _ _ _ h).1

theorem cleared_frame {last : UInt64} {d out : Diags} (path : Cleared last d out) :
    labelStep last out = none ∧ out.code = d.code ∧ out.start = d.start ∧ out.end = d.end ∧
      out.at = d.at ∧ out.text = d.text := by
  induction path with
  | stop _ done => exact ⟨done,rfl,rfl,rfl,rfl,rfl⟩
  | step d u _ pop _ ih =>
    obtain ⟨_,codes,starts,ends,offsets,text⟩ := label_progress _ _ _ pop
    rw [← codes, ← starts, ← ends, ← offsets, ← text]
    exact ih

theorem label_execution (base : LabelPass) (code : UInt8) (a b : UInt64) (m : Array UInt8)
    {last : UInt64} {d out : Diags} (path : Cleared last d out) :
    Settles (fun n => some (labelLoop base n last code d b m a)) (diag_push out code a b m) ∧
    Settles (fun n => «$block_diag_push_limit_4$fuel» n last code d b m a) (diag_push out code a b m) := by
  induction path with
  | stop d done =>
    refine ⟨⟨1,?_⟩,⟨labelStepCost,?_⟩⟩
    · rintro (_|n) h
      · omega
      · simp only [(label_step base ..).1, done]
    · intro n h
      obtain ⟨q,rfl⟩ : ∃ q, n = q + labelStepCost := ⟨_, (Nat.sub_add_cancel h).symm⟩
      simp only [(label_step base ..).2, done]
  | step d u out pop rest ih =>
    obtain ⟨⟨x,exec⟩,⟨y,checked⟩⟩ := ih
    refine ⟨⟨x+1,?_⟩,⟨y+labelStepCost,?_⟩⟩
    · rintro (_|n) h
      · omega
      · simp only [(label_step base ..).1, pop]
        exact exec n (by omega)
    · intro n h
      obtain ⟨q,rfl⟩ : ∃ q, n = q + labelStepCost := ⟨n-labelStepCost, by omega⟩
      simp only [(label_step base ..).2, pop]
      exact checked q (by omega)

def dropDiagnostic (d : Diags) (last : UInt64) : Diags :=
  { d with code := d.code.extract 0 last.toNat
           start := d.start.extract 0 last.toNat
           «end» := d.end.extract 0 last.toNat
           «at» := d.at.extract 0 last.toNat
           text := d.text.extract 0 (w32 d.at last).toNat }

def limitedPush (base : LabelPass) (n : Nat) := openl (labelLoop base n) openl3

def labelEntry := 3

theorem push_full (base : LabelPass) (n : Nat) (d : Diags) (code : UInt8)
    (a b : UInt64) (m : Array UInt8) (cap : UInt64) (full : d.code.size.toUInt64 ≥ cap) :
    let last := d.code.size.toUInt64 - 1
    let trimmed := dropDiagnostic d last
    limitedPush base n d code a b m cap = labelLoop base n last code trimmed b m a ∧
      «diag_push_limit$fuel» (m := Option) (n+labelEntry) d code a b m cap =
        «$block_diag_push_limit_4$fuel» n last code trimmed b m a := by
  simp only [limitedPush, openl, labelEntry, «diag_push_limit$fuel», «$block_diag_push_limit_0$fuel»,
    «$block_diag_push_limit_1$fuel», full, decide_true, ite_true]
  exact ⟨rfl,rfl⟩

def pushEntry := labelEntry + 1

theorem push_room (base : LabelPass) (n : Nat) (d : Diags) (code : UInt8)
    (a b : UInt64) (m : Array UInt8) (cap : UInt64) (room : ¬d.code.size.toUInt64 ≥ cap) :
    limitedPush base n d code a b m cap = diag_push d code a b m ∧
      «diag_push_limit$fuel» (m := Option) (n+pushEntry) d code a b m cap =
        some (diag_push d code a b m) := by
  simp only [limitedPush, openl, pushEntry, labelEntry, «diag_push_limit$fuel», «$block_diag_push_limit_0$fuel»,
    «$block_diag_push_limit_2$fuel», «$block_diag_push_limit_3$fuel», room, decide_false, Bool.false_eq_true, ite_false]
  exact ⟨rfl,rfl⟩

def RetainedDiagnostics (d : Diags) (cap : UInt64) (u : Diags) : Prop :=
  if d.code.size.toUInt64 ≥ cap then
    let last := d.code.size.toUInt64 - 1
    Cleared last (dropDiagnostic d last) u
  else u = d

theorem push_exact (base : LabelPass) (d : Diags) (code : UInt8)
    (a b : UInt64) (m : Array UInt8) (cap : UInt64) :
    ∃ u, RetainedDiagnostics d cap u ∧
      Settles (fun n => some (limitedPush base n d code a b m cap)) (diag_push u code a b m) ∧
      Settles (fun n => «diag_push_limit$fuel» n d code a b m cap) (diag_push u code a b m) := by
  by_cases full : d.code.size.toUInt64 ≥ cap
  · let last := d.code.size.toUInt64 - 1
    obtain ⟨u,path⟩ := labels_clear last (dropDiagnostic d last)
    obtain ⟨⟨x,exec⟩,⟨y,fuel⟩⟩ := label_execution base code a b m path
    refine ⟨u, by simpa only [RetainedDiagnostics, full, ite_true] using path, ⟨x,?_⟩, ⟨y+labelEntry,?_⟩⟩
    · intro n h
      simp only [(push_full base n d code a b m cap full).1]
      exact exec n h
    · intro n h
      obtain ⟨q,rfl⟩ : ∃ q, n = q + labelEntry := ⟨n-labelEntry, by omega⟩
      simp only [(push_full base q d code a b m cap full).2]
      exact fuel q (by omega)
  · refine ⟨d, by simp only [RetainedDiagnostics, full, ite_false], ⟨0,?_⟩, ⟨pushEntry,?_⟩⟩
    · intro n _
      exact congrArg some (push_room base n d code a b m cap full).1
    · intro n h
      obtain ⟨q,rfl⟩ : ∃ q, n = q + pushEntry := ⟨_, (Nat.sub_add_cancel h).symm⟩
      exact (push_room base q d code a b m cap full).2

def parserMessage (p : P) (kind limit : UInt64) (report : ReportLimit) (buf : Array UInt8) :=
  (limit_message buf kind limit p.src.size.toUInt64 report).2

def reported (p : P) (kind limit : UInt64) (report : ReportLimit) (d : Diags) :=
  { d with text := parserMessage p kind limit report d.text }

def halted (p : P) (kind : UInt64) (diags : Diags) :=
  { p with halted := true, halt_kind := kind, d := diags }

def exhaustion (labels : LabelPass) (skip : Skipping) (n : Nat) :=
  openj (limitedPush labels n) (opend (drainLoop skip n))

def exhaustEntry := 4

theorem halt_call (labels : LabelPass) (skip : Skipping) (n : Nat)
    (p : P) (kind limit : UInt64) (report : ReportLimit) (live : p.halted = false)
    (diags : Diags) (q : P)
    (write : limitedPush labels n p.d limitCode (parse_cur_start p) (parse_cur_start p)
        #[] p.max_diag = ((),diags))
    (writeFuel : «diag_push_limit$fuel» (m := Option) n p.d limitCode
        (parse_cur_start p) (parse_cur_start p) #[] p.max_diag = some ((),diags))
    (drain : opend (drainLoop skip n) (halted p kind (reported p kind limit report diags)) = ((),q))
    (drainFuel : «drain_events$fuel» (m := Option) n (halted p kind (reported p kind limit report diags)) = some ((),q)) :
    exhaustion labels skip n p kind limit report = ((),q) ∧
    «exhaust$fuel» (m := Option) (n+exhaustEntry) p kind limit report = some ((),q) := by
  simp only [exhaustion, openj, «exhaust$fuel», «$block_exhaust_0$fuel»,
    «$block_exhaust_2$fuel», «$block_exhaust_3$fuel», exhaustEntry, live, Bool.false_eq_true, ite_false,
    Id.run, pure]
  unfold limitCode at write writeFuel
  have emptyText : "".toUTF8.data = #[] := by rfl
  unfold halted reported parserMessage at drain drainFuel
  simp only [emptyText, write, writeFuel, drain, drainFuel, Bind.bind, Option.bind, and_self]

def Exhausted (p : P) (kind limit : UInt64) (report : ReportLimit) (q : P) : Prop :=
  if p.halted then q = p else
    ∃ u, RetainedDiagnostics p.d p.max_diag u ∧
      let loc := parse_cur_start p
      let updated := (diag_push u limitCode loc loc #[]).2
      Drains (halted p kind (reported p kind limit report updated)) q

theorem exhaust_exact (labels : LabelPass) (skip : Skipping) (p : P)
    (kind limit : UInt64) (report : ReportLimit) :
    ∃ q, Exhausted p kind limit report q ∧
      Settles (fun n => some (exhaustion labels skip n p kind limit report)) ((),q) ∧
      Settles (fun n => «exhaust$fuel» n p kind limit report) ((),q) := by
  cases live : p.halted with
  | true =>
    refine ⟨p, by simp [Exhausted, live], ⟨0,?_⟩, ⟨exhaustEntry,?_⟩⟩
    · intro n _
      simp only [exhaustion, openj, live, ite_true]
      rfl
    · intro n h
      obtain ⟨k,rfl⟩ : ∃ k, n = k + exhaustEntry := ⟨_, (Nat.sub_add_cancel h).symm⟩
      simp only [«exhaust$fuel», «$block_exhaust_0$fuel», «$block_exhaust_1$fuel», live, ite_true, exhaustEntry]
      rfl
  | false =>
    let loc := parse_cur_start p
    let msg : Array UInt8 := #[]
    obtain ⟨u,kept,⟨a,write⟩,⟨b,writeFuel⟩⟩ := push_exact labels p.d limitCode loc loc msg p.max_diag
    let updated := (diag_push u limitCode loc loc msg).2
    obtain ⟨q,path,⟨c,drain⟩,⟨e,drainFuel⟩⟩ :=
      drain_exact skip (halted p kind (reported p kind limit report updated))
    let bound := max (max a b) (max c e)
    have runs := fun (n : Nat) (h : n ≥ bound) =>
      halt_call labels skip n p kind limit report live updated q
        (Option.some.inj (write n (by unfold bound at h; omega)))
        (writeFuel n (by unfold bound at h; omega))
        (Option.some.inj (drain n (by unfold bound at h; omega)))
        (drainFuel n (by unfold bound at h; omega))
    refine ⟨q,?_,⟨bound,fun n h => congrArg some (runs n h).1⟩,⟨bound+exhaustEntry,?_⟩⟩
    · simp only [Exhausted, live, Bool.false_eq_true, ite_false]
      exact ⟨u,kept,path⟩
    · intro n h
      obtain ⟨k,rfl⟩ : ∃ k, n = k + exhaustEntry := ⟨n-exhaustEntry,by omega⟩
      exact (runs k (by omega)).2

def depthKind : UInt64 := 3
def depthCallCost := 5

def enteredDepth (p q : P) :=
  if p.halted then (false,p)
  else if p.depth ≥ p.max_depth then (false,q)
  else (true,{ p with depth := inc p.depth })

def recordedDepth (p q : P) (e : Ex) :=
  if p.halted then (placeholder p,p)
  else if widened e.h > p.max_depth then (placeholder q,q)
  else (e,p)

theorem depth_call (labels : LabelPass) (skip : Skipping) (n : Nat)
    (p q : P) (report : ReportLimit) (e : Ex)
    (exec : exhaustion labels skip n p depthKind p.max_depth report = ((),q))
    (fuel : «exhaust$fuel» (m := Option) (n+1) p depthKind p.max_depth report = some ((),q)) :
    openn (exhaustion labels skip n) p report = enteredDepth p q ∧
    «enter$fuel» (m := Option) (n+1+depthCallCost) p report = some (enteredDepth p q) ∧
    openp (exhaustion labels skip n) p e report = recordedDepth p q e ∧
    «record$fuel» (m := Option) (n+1+depthCallCost) p e report = some (recordedDepth p q e) := by
  unfold depthKind at exec fuel
  simp only [openn, openp, depthCallCost,
    «enter$fuel», «$block_enter_0$fuel», «$block_enter_1$fuel»,
    «$block_enter_2$fuel», «$block_enter_3$fuel», «$block_enter_5$fuel»,
    «$block_enter_6$fuel», «$block_enter_7$fuel»,
    «record$fuel», «$block_record_0$fuel», «$block_record_1$fuel»,
    «$block_record_2$fuel», «$block_record_3$fuel», «$block_record_5$fuel»,
    «$block_record_6$fuel», «$block_record_7$fuel», Id.run, pure,
    exec, fuel, Bind.bind, Option.bind, enteredDepth, recordedDepth, widened, decide_eq_true_eq, gt_iff_lt, true_and]
  simp only [apply_ite (fun v : Bool × P => some v), apply_ite (fun v : Ex × P => some v), and_self]

theorem depth_exact (labels : LabelPass) (skip : Skipping) (p : P)
    (report : ReportLimit) (e : Ex) :
    ∃ q, Exhausted p depthKind p.max_depth report q ∧
      Settles (fun n => some (openn (exhaustion labels skip n) p report)) (enteredDepth p q) ∧
      Settles (fun n => «enter$fuel» n p report) (enteredDepth p q) ∧
      Settles (fun n => some (openp (exhaustion labels skip n) p e report)) (recordedDepth p q e) ∧
      Settles (fun n => «record$fuel» n p e report) (recordedDepth p q e) := by
  obtain ⟨q,done,⟨a,exec⟩,⟨b,fuel⟩⟩ := exhaust_exact labels skip p depthKind p.max_depth report
  let bound := max a b
  have runs := fun n (h : n ≥ bound) =>
    depth_call labels skip n p q report e (Option.some.inj (exec n (by unfold bound at h; omega)))
      (fuel (n+1) (by unfold bound at h; omega))
  refine ⟨q,done,⟨bound,fun n h => congrArg some (runs n h).1⟩,⟨bound+1+depthCallCost,?_⟩,
    ⟨bound,fun n h => congrArg some (runs n h).2.2.1⟩,⟨bound+1+depthCallCost,?_⟩⟩
  · intro n h
    obtain ⟨k,rfl⟩ : ∃ k, n = k+1+depthCallCost := ⟨n-(1+depthCallCost),by omega⟩
    exact (runs k (by omega)).2.1
  · intro n h
    obtain ⟨k,rfl⟩ : ∃ k, n = k+1+depthCallCost := ⟨n-(1+depthCallCost),by omega⟩
    exact (runs k (by omega)).2.2.2

theorem retained_code {d u : Diags} {cap : UInt64} (kept : RetainedDiagnostics d cap u)
    (size : d.code.size ≤ cap.toNat) (positive : cap.toNat > 0) :
    u.code = d.code.extract 0 (cap.toNat-1) ∧
      u.code.size = min d.code.size (cap.toNat-1) := by
  have bound := cap.toNat_lt
  have exactSize : d.code.size.toUInt64.toNat = d.code.size := Nat.mod_eq_of_lt (by omega)
  unfold RetainedDiagnostics at kept
  split at kept
  next full =>
    change cap ≤ d.code.size.toUInt64 at full
    rw [UInt64.le_iff_toNat_le, exactSize] at full
    have last : (d.code.size.toUInt64 - 1).toNat = cap.toNat - 1 := by
      rw [UInt64.toNat_sub_of_le _ 1 (by rw [UInt64.le_iff_toNat_le, exactSize, UInt64.toNat_one]; omega),
        UInt64.toNat_one, exactSize]
      omega
    rw [(cleared_frame kept).2.1]
    simp only [dropDiagnostic, last, Array.size_extract, Nat.sub_zero, Nat.min_comm, and_self]
  next room =>
    change ¬cap ≤ d.code.size.toUInt64 at room
    rw [UInt64.le_iff_toNat_le, exactSize] at room
    rw [kept, Nat.min_eq_left (by omega)]
    exact ⟨(Array.extract_eq_self_of_le (by omega)).symm, rfl⟩

theorem exhaustion_frame {p q : P} {kind limit : UInt64} {report : ReportLimit}
    (stopped : Exhausted p kind limit report q) (live : p.halted = false)
    (order : InOrder p) (fits : p.ntok.toNat ≤ 2^31)
    (size : p.d.code.size ≤ p.max_diag.toNat) (positive : p.max_diag.toNat > 0) :
    q.halted = true ∧ q.halt_kind = kind ∧ q.t = p.t ∧ q.depth = p.depth ∧
      q.ev = (leaves p q.pos).toArray ∧ InOrder q ∧
      q.d.code = (p.d.code.extract 0 (p.max_diag.toNat-1)).push limitCode ∧
      q.d.code.size = min p.d.code.size (p.max_diag.toNat-1) + 1 := by
  simp only [Exhausted, live, Bool.false_eq_true, ite_false] at stopped
  obtain ⟨u,kept,path⟩ := stopped
  have ordered := drain_order path order fits
  have frame := drain_frame path
  obtain ⟨rows,count⟩ := retained_code kept size positive
  refine ⟨?_,?_,?_,?_,?_,ordered,?_,?_⟩
  all_goals rw [frame] <;> try rfl
  · exact congrArg (fun codes => Array.push codes limitCode) rows
  · change (u.code.push limitCode).size = _
    rw [Array.size_push, count]

theorem label_index (d : Diags) (fits : d.labels.size < 2^64) (live : 0 < d.labels.size) :
    (d.labels.size.toUInt64 - 1).toNat = d.labels.size - 1 := by
  have cast : d.labels.size.toUInt64.toNat = d.labels.size := Nat.mod_eq_of_lt fits
  rw [UInt64.toNat_sub_of_le _ 1 (by rw [UInt64.le_iff_toNat_le, cast, UInt64.toNat_one]; omega),
    UInt64.toNat_one, cast]

theorem dropped_label {last : UInt64} {d u : Diags} (step : labelStep last d = some u)
    (fits : d.labels.size < 2^64) :
    ∃ l, d.labels.toList = u.labels.toList ++ [l] ∧
      ¬ widened l.diagnostic < last ∧
      u.label_text = d.label_text.extract 0 (widened l.at).toNat := by
  have shorter := (label_progress _ _ _ step).1
  have idx := label_index d fits (by omega)
  unfold labelStep at step
  dsimp only at step
  split at step
  · split at step
    · contradiction
    next l get =>
      split at step
      · contradiction
      next old =>
        cases step
        refine ⟨l,?_,old,rfl⟩
        rw [idx, ← Array.getElem?_toList] at get
        simp only [trimLabel, Array.toList_extract, idx, List.extract_eq_take_drop, List.drop_zero]
        have split := List.take_append_drop (d.labels.size-1) d.labels.toList
        rw [List.drop_eq_getElem_cons (by simp; omega), List.drop_eq_nil_of_le (by simp; omega)] at split
        rw [List.getElem?_eq_getElem (by simp; omega), Option.some.injEq] at get
        rw [← get]
        exact split.symm
  · contradiction

theorem cleared_labels {last : UInt64} {d out : Diags} (path : Cleared last d out)
    (fits : d.labels.size < 2^64) :
    (∃ suffix, d.labels.toList = out.labels.toList ++ suffix ∧
      ∀ l ∈ suffix, ¬ widened l.diagnostic < last) ∧
    (∀ l, out.labels.toList.getLast? = some l → widened l.diagnostic < last) := by
  induction path with
  | stop d done =>
    refine ⟨⟨[],by simp⟩, ?_⟩
    intro l found
    rw [List.getLast?_eq_getElem?] at found
    have size := (List.getElem?_eq_some_iff.mp found).choose
    rw [Array.length_toList] at size
    rw [Array.length_toList, Array.getElem?_toList] at found
    have cast : d.labels.size.toUInt64.toNat = d.labels.size := Nat.mod_eq_of_lt fits
    have idx := label_index d fits (by omega)
    have live : d.labels.size.toUInt64 ≠ 0 := by
      unfold Ne
      rw [← UInt64.toNat_inj, cast, UInt64.toNat_zero]
      omega
    simp [labelStep, live, idx, found] at done
    exact done
  | step d u out pop rest ih =>
    obtain ⟨l,split,old,_⟩ := dropped_label pop fits
    have shorter := (label_progress _ _ _ pop).1
    obtain ⟨⟨suffix, kept, stale⟩, head⟩ := ih (by omega)
    refine ⟨⟨suffix ++ [l], by rw [split, kept, List.append_assoc], ?_⟩,head⟩
    intro label member
    rcases List.mem_append.mp member with prev | here
    · exact stale label prev
    · rw [List.mem_singleton.mp here]
      exact old

end Lookup.Vesper.InternerProof
