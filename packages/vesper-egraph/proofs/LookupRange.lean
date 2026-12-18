namespace Lookup.Vesper.InternerProof
open LookupEquations

abbrev RangeCopy := UInt64 → UInt64 → Tokens → UInt64 → Tokens → Tokens

def copyLoop (base : RangeCopy) : Nat → RangeCopy
  | 0 => base
  | n+1 => openg4 (copyLoop base n)

def copyRow (t r : Tokens) (i : UInt64) :=
  { r with kind := r.kind.push (u8_at t.kind i), start := r.start.push (u32_at t.start i),
           sym := r.sym.push (u32_at t.sym i) }

def rangeTable (t r : Tokens) (start count : Nat) (eof : UInt64) :=
  let rows := List.range' start count
  { r with
    kind := (r.kind.toList ++ rows.map (fun i : Nat => u8_at t.kind i.toUInt64) ++ [k_eof]).toArray
    start := (r.start.toList ++ rows.map (fun i : Nat => u32_at t.start i.toUInt64) ++ [narrow eof]).toArray
    sym := (r.sym.toList ++ rows.map (fun i : Nat => u32_at t.sym i.toUInt64) ++ [0]).toArray }

theorem range_split (t r : Tokens) (i eof : UInt64) (n : Nat) :
    rangeTable t r i.toNat (n+1) eof =
    rangeTable t (copyRow t r i) (i.toNat+1) n eof := by
  simp [rangeTable, List.range'_succ, copyRow]

/-- Two blocks to terminate and three per copied row. -/
def rangeStop := 2
def rangeStep := 3

theorem range_finished (base : RangeCopy) (t r : Tokens) (i z eof : UInt64)
    (last : ¬i < z) (n : Nat) :
    let done := rangeTable t r i.toNat 0 eof
    copyLoop base (n+1) i z r eof t = done ∧
    «$block_ranged_tokens_4$fuel» (m := Option) (n+rangeStop) i z r eof t = some done := by
  simp only [copyLoop, openg4, rangeStop, «$block_ranged_tokens_4$fuel»,
    «$block_ranged_tokens_6$fuel», last, decide_false]
  simp only [rangeTable, List.range'_zero, List.map_nil, List.append_nil,
    ← Array.toList_push, Array.toArray_toList]
  exact ⟨rfl,rfl⟩

theorem range_one (base : RangeCopy) (t r : Tokens) (i z eof : UInt64)
    (lt : i < z) (n : Nat) :
    copyLoop base (n+1) i z r eof t = copyLoop base n (i+1) z (copyRow t r i) eof t ∧
    «$block_ranged_tokens_4$fuel» (m := Option) (n+rangeStep) i z r eof t =
      «$block_ranged_tokens_4$fuel» n (i+1) z (copyRow t r i) eof t := by
  simp only [copyLoop, openg4, rangeStep, «$block_ranged_tokens_4$fuel»,
    «$block_ranged_tokens_5$fuel», «$block_ranged_tokens_7$fuel», lt, decide_true]
  exact ⟨rfl,rfl⟩

theorem range_rows (base : RangeCopy) (t r : Tokens) (i z eof : UInt64) :
    let result := rangeTable t r i.toNat (z.toNat - i.toNat) eof
    Settles (fun n => some (copyLoop base n i z r eof t)) result ∧
    Settles (fun n => «$block_ranged_tokens_4$fuel» n i z r eof t) result := by
  induction gap : z.toNat - i.toNat generalizing i r with
  | zero =>
    have last : ¬i < z := by rw [UInt64.lt_iff_toNat_lt]; omega
    refine ⟨⟨1,fun n ge => ?_⟩,⟨rangeStop,fun n ge => ?_⟩⟩
    · obtain ⟨k,rfl⟩ : ∃ k, n = k+1 := ⟨n-1,by omega⟩
      exact congrArg some (range_finished base t r i z eof last k).1
    · obtain ⟨k,rfl⟩ : ∃ k, n = k+rangeStop := ⟨n-rangeStop,by omega⟩
      exact (range_finished base t r i z eof last k).2
  | succ n ih =>
    have cap := z.toNat_lt
    have lt : i < z := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have next : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
    obtain ⟨⟨a,code⟩,⟨b,fuel⟩⟩ := ih (copyRow t r i) (i+1) (by omega)
    dsimp only
    rw [range_split,←next]
    refine ⟨⟨a+1,fun m ge => ?_⟩,⟨b+rangeStep,fun m ge => ?_⟩⟩
    · obtain ⟨k,rfl⟩ : ∃ k, m = k+1 := ⟨m-1,by omega⟩
      dsimp only
      rw [(range_one base t r i z eof lt k).1]
      exact code _ (by omega)
    · obtain ⟨k,rfl⟩ : ∃ k, m = k+rangeStep := ⟨m-rangeStep,by omega⟩
      dsimp only
      rw [(range_one base t r i z eof lt k).2]
      exact fuel _ (by omega)

def subtable (t : Tokens) (i z eof : UInt64) :=
  rangeTable t (tokens_new 0) i.toNat (z.toNat - i.toNat) eof

/-- The entry, capacity test, branch and preheader. -/
def rangeEntry := 4

theorem ranged_exact (base : RangeCopy) (t : Tokens) (i z eof : UInt64) :
    Settles (fun n => some (openg (copyLoop base n) t i z eof)) (subtable t i z eof) ∧
    Settles (fun n => «ranged_tokens$fuel» n t i z eof) (subtable t i z eof) := by
  obtain ⟨⟨a,code⟩,⟨b,fuel⟩⟩ := range_rows base t (tokens_new 0) i z eof
  refine ⟨⟨a,fun n ge => ?_⟩,⟨b+rangeEntry,fun n ge => ?_⟩⟩
  · by_cases lt : i < z <;> simp only [openg,lt,decide_true,decide_false] <;> exact code n ge
  · obtain ⟨m,rfl⟩ : ∃ m, n = m+rangeEntry := ⟨n-rangeEntry,by omega⟩
    by_cases lt : i < z <;>
      simp only [rangeEntry, «ranged_tokens$fuel», «$block_ranged_tokens_0$fuel»,
        «$block_ranged_tokens_1$fuel», «$block_ranged_tokens_2$fuel», «$block_ranged_tokens_3$fuel»,
        lt, decide_true, decide_false] <;> exact fuel m (by omega)

theorem copied_columns (t : Tokens) (i z eof : UInt64) :
    let rows := List.range' i.toNat (z.toNat - i.toNat)
    let r := subtable t i z eof
    r.kind.toList = rows.map (fun j : Nat => u8_at t.kind j.toUInt64) ++ [k_eof] ∧
    r.start.toList = rows.map (fun j : Nat => u32_at t.start j.toUInt64) ++ [narrow eof] ∧
    r.sym.toList = rows.map (fun j : Nat => u32_at t.sym j.toUInt64) ++ [0] := by
  have blank : (tokens_new 0).kind = #[] ∧ (tokens_new 0).start = #[] ∧ (tokens_new 0).sym = #[] :=
    ⟨rfl,rfl,rfl⟩
  simp [subtable, rangeTable, blank.1, blank.2.1, blank.2.2]

theorem copied_sizes (t : Tokens) (i z eof : UInt64) :
    let r := subtable t i z eof
    let n := z.toNat - i.toNat
    r.kind.size = n+1 ∧ r.start.size = n+1 ∧ r.sym.size = n+1 := by
  obtain ⟨a,b,c⟩ := copied_columns t i z eof
  simpa using And.intro (congrArg List.length a) (And.intro (congrArg List.length b) (congrArg List.length c))

theorem copied_end (t : Tokens) (i z eof : UInt64) :
    let r := subtable t i z eof
    let n := z.toNat - i.toNat
    r.kind[n]? = some k_eof ∧ r.start[n]? = some (narrow eof) ∧ r.sym[n]? = some 0 := by
  obtain ⟨a,b,c⟩ := copied_columns t i z eof
  simp [←Array.getElem?_toList, a, b, c]

theorem copied_at (t : Tokens) (i z eof : UInt64) (j : Nat)
    (inside : j < z.toNat - i.toNat) :
    let r := subtable t i z eof
    let row := (i.toNat + j).toUInt64
    r.kind[j]? = some (u8_at t.kind row) ∧
    r.start[j]? = some (u32_at t.start row) ∧ r.sym[j]? = some (u32_at t.sym row) := by
  obtain ⟨a,b,c⟩ := copied_columns t i z eof
  simp [←Array.getElem?_toList, a, b, c, List.getElem?_append, inside]

theorem read_u8 (a : Array UInt8) (i : UInt64) :
    u8_at a i = a[i.toNat]?.getD 0 := by
  simp only [u8_at, «$block_u8_at_0», Id.run]
  cases a[i.toNat]? <;> rfl

theorem copied_values (t : Tokens) (i z eof j : UInt64)
    (inside : j.toNat < z.toNat - i.toNat) (bounds : z.toNat ≤ t.kind.size) :
    let r := subtable t i z eof
    let row := (i.toNat + j.toNat).toUInt64
    token_kind r j = token_kind t row ∧ token_start r j = token_start t row ∧
    token_word r j = token_word t row ∧ token_sym r j = token_sym t row := by
  intro r row
  obtain ⟨a,b,c⟩ := copied_at t i z eof j.toNat inside
  have ix : row.toNat = i.toNat + j.toNat := Nat.mod_eq_of_lt (by have := z.toNat_lt; omega)
  have present : row.toNat < t.kind.size := by omega
  have sym : u32_at r.sym j = u32_at t.sym row := by rw [(at_exact ..).1,c]; rfl
  refine ⟨?_,?_,?_,?_⟩
  · rw [member_kind, member_kind, a, Option.getD_some, read_u8, Array.getElem?_eq_getElem present]
    rfl
  · change w32 r.start j = w32 t.start row
    rw [(at_exact ..).2,b,(at_exact ..).2, (at_exact ..).1]
    rfl
  · simp only [token_word, «$block_token_word_0», sym]
  · simp only [token_sym, «$block_token_sym_0», sym]

theorem end_at_next (t : Tokens) (i : UInt64) (n : Nat) (valid : n < t.start.size)
    (pos : i.toNat+1 = n) (fits : n < 2^64) : token_end t i = token_start t n.toUInt64 := by
  have shift : (inc i).toNat = n := by
    change (i+1).toNat = _
    rw [UInt64.toNat_add, UInt64.toNat_one, pos, Nat.mod_eq_of_lt fits]
  change token_end t i = w32 t.start n.toUInt64
  have cast : n.toUInt64.toNat = n := Nat.mod_eq_of_lt fits
  simp only [token_end, «$block_token_end_0», Id.run, shift, (at_exact ..).2, cast,
    Array.getElem?_eq_getElem valid]
  rfl

theorem sentinel_offset (t : Tokens) (i z : UInt64) (nonempty : i.toNat < z.toNat)
    (valid : z.toNat < t.start.size) :
    token_end t (z-1) = token_start t z := by
  have next : (z-1).toNat+1 = z.toNat := by
    rw [UInt64.toNat_sub_of_le _ 1 (UInt64.le_iff_toNat_le.mpr (by change 1 ≤ _; omega)),
      UInt64.toNat_one]
    omega
  simpa using end_at_next t (z-1) z.toNat valid next z.toNat_lt

theorem copied_span (t : Tokens) (i z eof j : UInt64)
    (inside : j.toNat < z.toNat - i.toNat) (bounds : z.toNat ≤ t.kind.size)
    (valid : z.toNat < t.start.size) (stop : eof = token_start t z) :
    let r := subtable t i z eof
    let row := (i.toNat + j.toNat).toUInt64
    token_end r j = token_end t row := by
  intro r row
  have cap := z.toNat_lt
  have ix : row.toNat = i.toNat + j.toNat := Nat.mod_eq_of_lt (by omega)
  have len := (copied_sizes t i z eof).2.1
  have atNext : j.toNat+1 < r.start.size := by rw [len]; omega
  rw [end_at_next r j _ atNext rfl (by omega),
    end_at_next t row (i.toNat+(j.toNat+1)) (by omega) (by omega) (by omega)]
  have cast : (j.toNat+1).toUInt64.toNat = j.toNat+1 := Nat.mod_eq_of_lt (by omega)
  by_cases more : j.toNat+1 < z.toNat - i.toNat
  · have start := (copied_values t i z eof (j.toNat+1).toUInt64 (by omega) bounds).2.1
    rw [cast] at start
    exact start
  · have last : j.toNat+1 = z.toNat - i.toNat := by omega
    have final : (i.toNat+(j.toNat+1)).toUInt64 = z := by rw [show i.toNat+(j.toNat+1) = z.toNat by omega]; simp
    have width : eof.toNat < 2^32 := by
      rw [stop]
      change (w32 t.start z).toNat < _
      rw [(at_exact ..).2, wide_exact]
      exact UInt32.toNat_lt _
    rw [final,← stop]
    change w32 r.start (j.toNat+1).toUInt64 = eof
    rw [(at_exact ..).2, cast, last, (copied_end t i z eof).2.1, Option.getD_some, narrow_back eof width]

theorem copied_name (t : Tokens) (i z eof j : UInt64) (map : Array UInt32)
    (inside : j.toNat < z.toNat - i.toNat) (bounds : z.toNat ≤ t.kind.size)
    (valid : z.toNat < t.start.size) (stop : eof = token_start t z) :
    token_name (subtable t i z eof) map j = token_name t map (i.toNat+j.toNat).toUInt64 := by
  have key : tokenKey (subtable t i z eof) j = tokenKey t (i.toNat+j.toNat).toUInt64 := by
    unfold tokenKey
    rw [(copied_at t i z eof _ inside).2.2, Option.getD_some, (at_exact ..).1]
  simp only [token_dispatch, key, (copied_values t i z eof j inside bounds).2.1,
    copied_span t i z eof j inside bounds valid stop]

inductive RangeMode where
  | editor (diagnostics sites : UInt64)
  | batch

def batchDiagnosticLimit : UInt64 := 64

def beforeRange (mode : RangeMode) (source : Array UInt8) (syms depth : UInt64) :=
  let limit := match mode with
    | .editor d _ => d
    | .batch => batchDiagnosticLimit
  let p := indexResult (parseInput source (tokens_new 0) diags_new syms limit depth)
  match mode with
  | .editor _ sites => { p with editor := true, site_limit := sites }
  | .batch => { p with notes := true }

def prepareRange (mode : RangeMode) (base : Indexing) (n : Nat)
    (source : Array UInt8) (syms depth : UInt64) :=
  let init := openA (openQ (indexLoop base n))
  match mode with
  | .editor d sites => opena init source syms d depth sites
  | .batch => openb init source syms depth

noncomputable def prepareFuel (mode : RangeMode) (n : Nat)
    (source : Array UInt8) (syms depth : UInt64) : Option P :=
  match mode with
  | .editor d sites => «editor_parser$fuel» n source syms d depth sites
  | .batch => «ranged_parser$fuel» n source syms depth

theorem prepare_exact (mode : RangeMode) (base : Indexing)
    (source : Array UInt8) (syms depth : UInt64) :
    let p := beforeRange mode source syms depth
    p.rows_trail.size = 0 ∧ p.vals_trail.size = 0 ∧
    Settles (fun n => some (prepareRange mode base n source syms depth)) p ∧
    Settles (fun n => prepareFuel mode n source syms depth) p := by
  let limit := match mode with
    | .editor d _ => d
    | .batch => batchDiagnosticLimit
  obtain ⟨_,⟨a,code⟩,⟨b,fuel⟩⟩ :=
    parser_input base source (tokens_new 0) diags_new syms limit depth
  refine ⟨?_,?_,⟨a,fun n ge => ?_⟩,⟨b+1,fun n ge => ?_⟩⟩
  · cases mode <;> rfl
  · cases mode <;> rfl
  · have ready := Option.some.inj (code n ge)
    cases mode <;> simp only [limit,batchDiagnosticLimit] at ready <;>
      simp only [prepareRange, opena, openb, ready] <;> rfl
  · obtain ⟨k,rfl⟩ : ∃ k, n = k+1 := ⟨n-1,by omega⟩
    have ready := fuel k (by omega)
    cases mode <;> simp only [limit,batchDiagnosticLimit] at ready <;>
      simp only [prepareFuel, «editor_parser$fuel», «ranged_parser$fuel», ready] <;> rfl

def postReset (mode : RangeMode) (p : P) :=
  match mode with
  | .editor .. => p
  | .batch => { p with editor := false, param_notes := #[], bounds := 0 }

def resetRange (mode : RangeMode) (base : EditorLoops) (n : Nat) :=
  match mode with
  | .editor .. => runEditor base n
  | .batch => openh (runEditor base n)

noncomputable def resetRangeFuel (mode : RangeMode) : Nat → P → Tokens → Option (Unit × P) :=
  match mode with
  | .editor .. => «editor_reset$fuel»
  | .batch => «ranged_reset$fuel»

theorem reset_exact (mode : RangeMode) (base : EditorLoops) (p : P) (t : Tokens)
    (rowWidth : p.rows_trail.size < 2^64) (valWidth : p.vals_trail.size < 2^64) :
    ∃ rows vals,
      let q := postReset mode (freshParser p t rows vals)
      Settles (fun n => some (resetRange mode base n p t)) ((),q) ∧
      Settles (fun n => resetRangeFuel mode n p t) ((),q) := by
  obtain ⟨rows,vals,⟨a,code⟩,⟨b,fuel⟩⟩ := editor_exact base p t rowWidth valWidth
  refine ⟨rows,vals,⟨a,fun n ge => ?_⟩,⟨b+1,fun n ge => ?_⟩⟩
  · have ready := Option.some.inj (code n ge)
    cases mode <;> simp only [resetRange,openh,ready] <;> rfl
  · cases mode with
    | editor => exact fuel n (by omega)
    | batch =>
      obtain ⟨k,rfl⟩ : ∃ k, n = k+1 := ⟨n-1,by omega⟩
      have ready := fuel k (by omega)
      simp only [resetRangeFuel, «ranged_reset$fuel», ready]
      rfl

structure RangeInput where
  mode : RangeMode
  src : Array UInt8
  syms : UInt64
  depth : UInt64
  original : Tokens
  first : UInt64
  stop : UInt64
  eof : UInt64

def RangeInput.table (r : RangeInput) := subtable r.original r.first r.stop r.eof

def RunsRange (r : RangeInput) (base : EditorLoops) (copy : RangeCopy) (q : P) :=
  Settles (fun n =>
    let p := prepareRange r.mode base.index n r.src r.syms r.depth
    let rows := openg (copyLoop copy n) r.original r.first r.stop r.eof
    some (resetRange r.mode base n p rows)) ((),q) ∧
  Settles (fun n => do
    let p ← prepareFuel r.mode n r.src r.syms r.depth
    let rows ← «ranged_tokens$fuel» n r.original r.first r.stop r.eof
    resetRangeFuel r.mode n p rows) ((),q)

theorem runs_range (r : RangeInput) (base : EditorLoops) (copy : RangeCopy) :
    let p := beforeRange r.mode r.src r.syms r.depth
    ∃ rows vals, RunsRange r base copy (postReset r.mode (freshParser p r.table rows vals)) := by
  intro p
  obtain ⟨rowEmpty,valEmpty,⟨a,init⟩,⟨b,initFuel⟩⟩ :=
    prepare_exact r.mode base.index r.src r.syms r.depth
  obtain ⟨⟨c,cols⟩,⟨d,colsFuel⟩⟩ := ranged_exact copy r.original r.first r.stop r.eof
  obtain ⟨rows,vals,⟨e,reset⟩,⟨f,resetFuel⟩⟩ := reset_exact r.mode base p r.table
    (by rw [rowEmpty]; decide) (by rw [valEmpty]; decide)
  refine ⟨rows,vals,⟨a+c+e,fun n ge => ?_⟩,⟨b+d+f,fun n ge => ?_⟩⟩
  · dsimp only
    rw [Option.some.inj (init n (by omega)),Option.some.inj (cols n (by omega))]
    exact reset n (by omega)
  · have ready : prepareFuel r.mode n r.src r.syms r.depth = some p := initFuel n (by omega)
    have copied : «ranged_tokens$fuel» (m := Option) n r.original r.first r.stop r.eof =
        some r.table := colsFuel n (by omega)
    dsimp only
    rw [ready,copied]
    exact resetFuel n (by omega)

def RangeIndex (t : Tokens) (q : P) : Prop :=
    q.t = t ∧ q.ntok.toNat = t.kind.size ∧
      q.ev = #[] ∧ q.pos = 0 ∧
      (∀ pos off : UInt64, pos.toNat ≤ t.kind.size → off.toNat < 2^32 →
        let v := { q with pos := pos }
        idx v off = atOffset t pos off ∧
          nth v off = token_kind t (atOffset t pos off) ∧
          tword v (idx v off) = token_word t (atOffset t pos off)) ∧
      ∀ pos j : UInt64, AtOperator t pos j →
        let v := { q with pos := pos }
        token_index v pos 0 = j ∧ idx v 0 = j ∧ kind v = token_kind t j

theorem post_lookahead {entry q : P} {t : Tokens} (mode : RangeMode)
    (initial : Initial entry t) (empty : entry.ev = #[])
    (size : t.kind.size < 2^32) (frame : NameFrame (indexResult entry) q) :
    RangeIndex t (postReset mode q) := by
  have init := indexed_frame entry entry.ntok.toNat
  have ranked := ranked_rows initial entry.ntok.toNat
  have count : (indexResult entry).ntok.toNat = t.kind.size := by
    change (indexed entry entry.ntok.toNat).ntok.toNat = _
    rw [ranked.count]
    exact Nat.mod_eq_of_lt (by omega)
  unfold NameFrame at frame
  rw [frame]
  cases mode <;>
    refine ⟨ranked.tokens,count,init.1.trans empty,init.2.trans initial.pos,
      (fun pos off within small => lookahead_exact initial size pos off within small),?_⟩
  all_goals
    intro pos j atOp
    obtain ⟨ti,idxAt,_,_,token⟩ := significant_index initial size pos j atOp
    exact ⟨ti,idxAt,token⟩

theorem range_lookahead (r : RangeInput) (base : EditorLoops) (copy : RangeCopy)
    (size : r.table.kind.size < 2^32) :
    ∃ q, RunsRange r base copy q ∧ RangeIndex r.table q := by
  obtain ⟨rows,vals,run⟩ := runs_range r base copy
  let p := beforeRange r.mode r.src r.syms r.depth
  let entry := freshInput p r.table rows vals
  have initial : Initial entry r.table := ⟨rfl,rfl,rfl,rfl,rfl⟩
  have frame : NameFrame (indexResult entry) (freshParser p r.table rows vals) :=
    (contextual_exact base.names (indexResult entry)).1
  exact ⟨_,run,post_lookahead r.mode initial rfl size frame⟩

theorem copied_operator (r : RangeInput) (pos j : UInt64)
    (inside : j.toNat < r.stop.toNat - r.first.toNat)
    (bounds : r.stop.toNat ≤ r.original.kind.size)
    (before : pos.toNat ≤ j.toNat)
    (hit : AtOperator r.original (r.first.toNat+pos.toNat).toUInt64
      (r.first.toNat+j.toNat).toUInt64) :
    AtOperator r.table pos j := by
  have cap := r.stop.toNat_lt
  have n : r.table.kind.size = r.stop.toNat-r.first.toNat+1 :=
    (copied_sizes _ _ _ _).1
  have lo : (r.first.toNat+pos.toNat).toUInt64.toNat = r.first.toNat+pos.toNat :=
    Nat.mod_eq_of_lt (by omega)
  have hi : (r.first.toNat+j.toNat).toUInt64.toNat = r.first.toNat+j.toNat :=
    Nat.mod_eq_of_lt (by omega)
  obtain ⟨_,_,gap,plain⟩ := hit
  rw [lo,hi] at gap
  refine ⟨before,by omega,?_,?_⟩
  · intro index lower upper
    have cast : index.toUInt64.toNat = index := Nat.mod_eq_of_lt (by omega)
    have code := (copied_values r.original r.first r.stop r.eof index.toUInt64 (by omega) bounds).1
    rw [cast] at code
    rw [RangeInput.table,code]
    exact gap _ (by omega) (by omega)
  · rw [RangeInput.table,(copied_values r.original r.first r.stop r.eof j inside bounds).1]
    exact plain

/-- Transfer an operator dispatch and its exact source-name branch from
    the uncut lexer table to either range parser, including final rows. -/
theorem range_dispatch (r : RangeInput) (base : EditorLoops) (copy : RangeCopy)
    (pos j : UInt64) (map : Array UInt32) (word after : String) (min : UInt8)
    (inside : j.toNat < r.stop.toNat - r.first.toNat)
    (bounds : r.stop.toNat ≤ r.original.kind.size)
    (valid : r.stop.toNat < r.original.start.size)
    (eof : r.eof = token_start r.original r.stop)
    (size : r.stop.toNat - r.first.toNat + 1 < 2^32)
    (le : pos.toNat ≤ j.toNat)
    (hit : AtOperator r.original (r.first.toNat+pos.toNat).toUInt64
      (r.first.toNat+j.toNat).toUInt64)
    (op : ArithmeticToken word after (token_kind r.original (r.first.toNat+j.toNat).toUInt64)) :
    let row := (r.first.toNat+j.toNat).toUInt64
    let k := token_kind r.original row
    ∃ q, RunsRange r base copy q ∧
      let v := { q with pos := pos }
      idx v 0 = j ∧ kind v = k ∧ token_name v.t map (idx v 0) = token_name r.original map row ∧
      (precedence (kind v) <<< 1).toNat = (level k).toNat ∧
      binary_step (kind v) 0 min = leftBinary (level k) min ∧
      ∀ skip : Skipping, ∃ u, u.t = r.table ∧ u.pos = j+1 ∧
        Settles (fun n => some (openU (openV (skipLoop skip n)) v)) (j,u) ∧
        Settles (fun n => «bump$fuel» n v) (j,u) := by
  intro row k
  have len : r.table.kind.size = r.stop.toNat - r.first.toNat + 1 := (copied_sizes ..).1
  obtain ⟨q,run,same,count,_,_,_,index⟩ := range_lookahead r base copy (by omega)
  have atOp := copied_operator r pos j inside bounds le hit
  obtain ⟨_,selected,kindAt⟩ := index pos j atOp
  have code : token_kind r.table j = k :=
    (copied_values r.original r.first r.stop r.eof j inside bounds).1
  obtain ⟨_,live,power,step⟩ := parser_operator word after k min op
  let v := { q with pos := pos }
  have tokens : v.t = r.table := same
  have branch : token_name v.t map (idx v 0) = token_name r.original map row := by
    have sel : idx v 0 = j := selected
    rw [sel,tokens]
    exact copied_name _ _ _ _ _ _ inside bounds valid eof
  rw [code] at kindAt
  refine ⟨q,run,selected,kindAt,branch,?_,?_,?_⟩
  · rw [kindAt]; exact power
  · rw [kindAt]; exact step
  · intro skip
    obtain ⟨u,eq,done,exec,fuel⟩ := bump_index skip v j
      (by rw [tokens]; exact count)
      (by rw [tokens]; exact atOp)
      (by rw [tokens,code]; exact live)
    exact ⟨u,eq.trans tokens,done,exec,fuel⟩

theorem range_registered (r : RangeInput) (base : EditorLoops) (copy : RangeCopy)
    {t : Interner} {history : List String} (reg : Registered t history)
    (before word after : String) (p : UInt64) (k min : UInt8)
    (start : p.toNat = before.toUTF8.data.size)
    (operator : ArithmeticToken word after k)
    (source : r.src = (before ++ word ++ after).toUTF8.data)
    (fits : r.src.size < 2^32)
    {c : Bool} {profile : UInt8} {tokens diagnostics : UInt64}
    (run : Complete r.src profile c tokens diagnostics r.original)
    (map : Array UInt32) (pos j : UInt64)
    (inside : j.toNat < r.stop.toNat - r.first.toNat)
    (bounds : r.stop.toNat < r.original.kind.size)
    (eof : r.eof = token_end r.original (r.stop-1))
    (ceiling : tokens.toNat + 1 < 2^32)
    (offset : token_start r.original (r.first.toNat+j.toNat).toUInt64 = p)
    (le : pos.toNat ≤ j.toNat)
    (gap : ∀ h, r.first.toNat + pos.toNat ≤ h → h < r.first.toNat + j.toNat →
      trivia_kind (token_kind r.original h.toUInt64) = true)
    (count : t.hashes.size + 1 < 2^32)
    (width : t.text.toUTF8.data.size + 2 < 2^64) :
    Visits r.src profile c tokens diagnostics (r.first.toNat+j.toNat) p
      (initIR r.src c).1 0 r.original ∧
    ∃ q, RunsRange r base copy q ∧
      let v := { q with pos := pos }
      idx v 0 = j ∧ kind v = k ∧
      (precedence (kind v) <<< 1).toNat = (level k).toNat ∧
      binary_step (kind v) 0 min = leftBinary (level k) min ∧
      token_name v.t map (idx v 0) = TokenName.TokenSourceRange p (p+2) ∧
      ∃ id u, SourceCall (before ++ word ++ after) v.t map (idx v 0) t id u ∧
        Added t [word] u ∧ Registered u (history ++ [word]) ∧ Named u word.toUTF8.data id := by
  have cap := r.stop.toNat_lt
  have lo : (r.first.toNat+pos.toNat).toUInt64.toNat = r.first.toNat+pos.toNat :=
    Nat.mod_eq_of_lt (by omega)
  have hi : (r.first.toNat+j.toNat).toUInt64.toNat = r.first.toNat+j.toNat :=
    Nat.mod_eq_of_lt (by omega)
  rw [source] at fits run
  obtain ⟨visit,code,location,_,id,u,⟨x,y,name,dispatch,span,registration⟩,added⟩ :=
    completed_registration reg before word after p k start operator fits run map _
      (by rw [hi]; omega) offset count width
  obtain ⟨aligned,empty,_⟩ := entered (before ++ word ++ after).toUTF8.data c
  obtain ⟨cols,limit,_⟩ := cursor_pass (operator_at _ _ _ _ _ start operator fits) run aligned
    (by omega) (fun _ h _ => False.elim (by omega))
  have valid : r.stop.toNat < r.original.start.size := by rw [cols.offsets]; exact bounds
  have stop := eof.trans (sentinel_offset r.original r.first r.stop (by omega) valid)
  have hit : AtOperator r.original (r.first.toNat+pos.toNat).toUInt64
      (r.first.toNat+j.toNat).toUInt64 := by
    unfold AtOperator
    rw [lo,hi,code]
    exact ⟨by omega,by omega,gap,(parser_operator word after k min operator).1⟩
  obtain ⟨q,execute,selected,kindAt,same,power,step,_⟩ :=
    range_dispatch r base copy pos j map word after min inside (Nat.le_of_lt bounds) valid stop
      (by omega) le hit (by rw [code]; exact operator)
  rw [hi,←source] at visit
  rw [code] at kindAt power step
  refine ⟨visit,q,execute,selected,kindAt,power,step,same.trans location,id,u,?_,added⟩
  exact ⟨x,y,name,same.trans dispatch,span,registration⟩


end Lookup.Vesper.InternerProof
