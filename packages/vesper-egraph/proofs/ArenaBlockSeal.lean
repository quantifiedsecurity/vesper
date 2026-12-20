namespace Resumption.Vesper.Temporaries
open Transfer

def incoming (s : Ssa) (f : Func) (dest var : UInt32) (i : Nat) :=
  valueAt s (edgeKey s f dest var i)

def runIncoming (s : Ssa) (f : Func) (dest sentinel var : UInt32) :=
  lookupResult (collected s dest (incoming s f dest var)) f sentinel dest

structure Readable (s : Ssa) (f : Func) (dest var : UInt32) : Prop where
  idle : s.call_kind.size = 0
  args : s.call_a.size = 0
  blocks : s.call_b.size = 0
  space : s.results.size + (predCount s dest).toNat < 2^64
  present : ∀ j < (predCount s dest).toNat, incoming s f dest var j ≠ invalid

theorem restored_results (s : Ssa) (f : Func) (dest sentinel var : UInt32)
    (room : s.results.size < 2^64) :
    (runIncoming s f dest sentinel var).2.1.call_kind = s.call_kind ∧
    (runIncoming s f dest sentinel var).2.1.results = s.results := by
  let ready := collected s dest (incoming s f dest var)
  let z := tally ready f (predStart ready dest) sentinel ⟨invalid,true,false⟩ 0 (predCount ready dest).toNat
  have trim : ready.results.extract 0 (predStart ready dest).toNat = s.results := by
    unfold ready
    rw [collected_start,show s.results.size.toUInt64.toNat = s.results.size from Nat.mod_eq_of_lt room]
    exact collect_trim _ _ _
  have shape : ∀ a : PredTally,
      let out := finishTally ready f sentinel dest (predStart ready dest) (predCount ready dest) a
      out.2.1.call_kind = s.call_kind ∧ out.2.1.results = s.results := by
    intro a
    cases seen : a.seen <;> cases same : a.same <;>
      simp only [finishTally,seen,same,Bool.not_true,Bool.not_false,Bool.false_eq_true,ite_true,ite_false,
        missingLookup,trim,and_true] <;> rfl
  exact shape z

theorem resolve_incoming (r : Resolver) (s : Ssa) (f : Func) (dest sentinel var ty : UInt32)
    (readable : Readable s f dest var) :
    ∃ q, ∀ k ≥ q, (do
      let (_,queued) ← «Ssa::begin_predecessors_lookup$fuel» (m := Option) k s sentinel dest
      «Ssa::run_state_machine$fuel» (m := Option) k queued f var ty) =
      some (runIncoming s f dest sentinel var) := by
  obtain ⟨idle,a,b,space,hits⟩ := readable
  let out := runIncoming s f dest sentinel var
  obtain ⟨calls,results⟩ := restored_results s f dest sentinel var (by omega)
  exact queue_result r s f dest sentinel var ty out.1 (incoming s f dest var) idle a b
    (fun j lt => ⟨rfl,hits j lt⟩) out.2.1 out.2.2 (by unfold out; rw [calls,idle])
    (by unfold out; rw [results]; omega) (lookup_result _ _ _ _)

def pendingVar (s : Ssa) (row : Vesper.List) (i : UInt64) :=
  u32_at s.undef_pool (w row.l0 + i)

def pendingParam (f : Func) (dest : UInt32) (row : Vesper.List) (i : UInt64) :=
  «Func::param» f dest («Func::nparams» f dest - (row.ln - n32 i))

def nextIncoming (s : Ssa) (f : Func) (dest : UInt32) (row : Vesper.List) (i : UInt64) :=
  runIncoming s f dest (pendingParam f dest row i) (pendingVar s row i)

def sealReads (s : Ssa) (f : Func) (dest : UInt32) (row : Vesper.List) (i : UInt64) :
    Nat → Unit × Ssa × Func
  | 0 => ((),Session.finishedSeal s dest,f)
  | n+1 =>
    let next := nextIncoming s f dest row i
    sealReads next.2.1 next.2.2 dest row (i+1) n

def DirectReads (s : Ssa) (f : Func) (dest : UInt32) (row : Vesper.List) (i : UInt64) : Nat → Prop
  | 0 => True
  | n+1 =>
    let next := nextIncoming s f dest row i
    Readable s f dest (pendingVar s row i) ∧ DirectReads next.2.1 next.2.2 dest row (i+1) n

abbrev sealStopDepth : Nat := 2
abbrev sealReadDepth : Nat := 3

theorem seal_reads (r : Resolver) (s : Ssa) (f : Func) (dest : UInt32) (row : Vesper.List) (i : UInt64)
    (n : Nat) (left : (w row.ln).toNat - i.toNat = n) (ok : DirectReads s f dest row i n) :
    ∃ q, ∀ k ≥ q, «$block_Ssa::seal_one_block_8$fuel» (m := Option)
      k i (w row.ln) row row.ln dest f s = some (sealReads s f dest row i n) := by
  induction n generalizing i s f with
  | zero =>
    have done : ¬i < w row.ln := by rw [UInt64.lt_iff_toNat_lt]; omega
    refine ⟨sealStopDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' hk
    simp only [«$block_Ssa::seal_one_block_8$fuel»,decide_eq_false done,Bool.false_eq_true,ite_false]
    rfl
  | succ n ih =>
    obtain ⟨more,step⟩ := pool_index i (w row.ln) n left
    let val := pendingParam f dest row i
    let var := pendingVar s row i
    let next := nextIncoming s f dest row i
    rw [DirectReads] at ok
    obtain ⟨q,run⟩ := ih next.2.1 next.2.2 (i+1) step ok.2
    obtain ⟨p,read⟩ := resolve_incoming r s f dest val var («Func::value_type» f val) ok.1
    refine ⟨max p q+sealReadDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show sealReadDepth ≤ k by omega)
    have joined := read (m+1) (by omega)
    simp only [«$block_Ssa::seal_one_block_8$fuel»,«$block_Ssa::seal_one_block_9$fuel»,
      decide_eq_true more,ite_true]
    cases queued : «Ssa::begin_predecessors_lookup$fuel» (m := Option) (m+1) s val dest with
    | none =>
      simp only [queued,Option.bind_eq_bind,Option.bind_none] at joined
      contradiction
    | some pair =>
      obtain ⟨_,queue⟩ := pair
      simp only [queued,Option.bind_eq_bind,Option.bind_some] at joined
      unfold val pendingParam at queued
      simp only [val,var,pendingParam,pendingVar] at joined
      simp only [queued,Option.bind_eq_bind,Option.bind_some,joined,«$block_Ssa::seal_one_block_11$fuel»]
      exact run m (by omega)

def undefRow (s : Ssa) (dest : UInt32) :=
  «Option::unwrap_or» s.undef[(w dest).toNat]? no_list

def startSeal (s : Ssa) (f : Func) (dest : UInt32) :=
  let m := Session.marked s dest
  if «Ssa::npreds» m dest == 1 then Session.singlePred m f dest else m

def sealedResult (s : Ssa) (f : Func) (dest : UInt32) :=
  let row := undefRow s dest
  if «Ssa::is_sealed» s dest then ((),s,f)
  else sealReads (startSeal s f dest) f dest row 0 (w row.ln).toNat

def CanSeal (s : Ssa) (f : Func) (dest : UInt32) :=
  let row := undefRow s dest
  «Ssa::is_sealed» s dest = false →
    DirectReads (startSeal s f dest) f dest row 0 (w row.ln).toNat

abbrev sealPrefixDepth : Nat := 6
abbrev alreadySealedDepth : Nat := 3

theorem seal_one (r : Resolver) (s : Ssa) (f : Func) (dest : UInt32) (ready : CanSeal s f dest) :
    ∃ q, ∀ k ≥ q, «Ssa::seal_one_block$fuel» (m := Option) k s f dest =
      some (sealedResult s f dest) := by
  cases sealed : «Ssa::is_sealed» s dest with
  | true =>
    refine ⟨alreadySealedDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' hk
    simp only [«Ssa::seal_one_block$fuel»,«$block_Ssa::seal_one_block_0$fuel»,sealedResult,sealed,ite_true]
    rfl
  | false =>
    let row := undefRow s dest
    obtain ⟨q,run⟩ := seal_reads r (startSeal s f dest) f dest row 0 (w row.ln).toNat rfl (ready sealed)
    refine ⟨q+sealPrefixDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show sealPrefixDepth ≤ k by omega)
    cases single : «Ssa::npreds» (Session.marked s dest) dest == 1 <;>
      simp only [Session.marked] at single <;>
      simp only [«Ssa::seal_one_block$fuel»,«$block_Ssa::seal_one_block_0$fuel»,
        «$block_Ssa::seal_one_block_2$fuel»,«$block_Ssa::seal_one_block_3$fuel»,
        «$block_Ssa::seal_one_block_5$fuel»,«$block_Ssa::seal_one_block_6$fuel»,
        «$block_Ssa::seal_one_block_7$fuel»,sealedResult,startSeal,Session.marked,sealed,single,
        Bool.false_eq_true,ite_false,ite_true] at run ⊢ <;>
      exact run m (by omega)

theorem seal_ssa (r : Resolver) (s : Ssa) (f : Func) (dest : UInt32) (ready : CanSeal s f dest) :
    ∃ q, ∀ k ≥ q, «Ssa::seal_block$fuel» (m := Option) k s f dest =
      some (sealedResult s f dest) := by
  obtain ⟨q,run⟩ := seal_one r s f dest ready
  refine ⟨q+1,?_⟩
  rintro (_|m) hk
  · omega
  simp only [«Ssa::seal_block$fuel»,run m (by omega)]
  cases sealedResult s f dest with
  | mk u rest => cases u; rfl

def markAdded (b : Builder) (i : UInt64) :=
  let id := u32_at b.ssa.added i
  if «Builder::is_pristine» b id then markAt b id partialStatus else b

def updateAdded (b : Builder) (i : UInt64) : Nat → Builder
  | 0 => settled b
  | n+1 => updateAdded (markAdded b i) (i+1) n

abbrev effectExitDepth : Nat := 2
abbrev effectStepDepth : Nat := 5
abbrev effectStatusDepth : Nat := 2
abbrev effectEntryDepth : Nat := 2

theorem added_room (b : Builder) (i : UInt64) (fits : b.status.size < 2^64) :
    (markAdded b i).status.size < 2^64 := by
  let id := u32_at b.ssa.added i
  simp only [markAdded]
  split
  · unfold markAt
    rw [(mark_fields _ _ _ _).2.2.2.2]
    have := id.toNat_lt
    unfold id at this
    omega
  · exact fits

theorem update_added (r : Resolver) (b : Builder) (i stop : UInt64) (n : Nat)
    (left : stop.toNat - i.toNat = n) (fits : b.status.size < 2^64) :
    ∃ q, ∀ k ≥ q, «$block_Builder::handle_side_effects_1$fuel» (m := Option)
      k i stop b = some ((),updateAdded b i n) := by
  induction n generalizing i b with
  | zero =>
    have done : ¬i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    refine ⟨effectExitDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' hk
    simp only [«$block_Builder::handle_side_effects_1$fuel»,decide_eq_false done,Bool.false_eq_true,ite_false]
    rfl
  | succ n ih =>
    obtain ⟨more,step⟩ := pool_index i stop n left
    obtain ⟨q,run⟩ := ih (markAdded b i) (i+1) step (added_room b i fits)
    obtain ⟨p,set⟩ := set_status b (u32_at b.ssa.added i) partialStatus r.status fits
    refine ⟨max p q+effectStepDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show effectStepDepth ≤ k by omega)
    rw [updateAdded]
    cases test : «Builder::is_pristine» b (u32_at b.ssa.added i) <;>
      simp only [markAdded,«$block_Builder::handle_side_effects_1$fuel»,«$block_Builder::handle_side_effects_2$fuel»,
        «$block_Builder::handle_side_effects_4$fuel»,«$block_Builder::handle_side_effects_5$fuel»,
        «$block_Builder::handle_side_effects_6$fuel»,«$block_Builder::handle_side_effects_7$fuel»,
        decide_eq_true more,test,ite_true,Bool.false_eq_true,ite_false,(set (m+effectStatusDepth) (by omega)).2,
        Option.bind_eq_bind,Option.bind_some,mark_frame] at run ⊢ <;>
      exact run m (by omega)

def afterAdded (b : Builder) := updateAdded b 0 b.ssa.added.size.toUInt64.toNat

theorem after_added (r : Resolver) (b : Builder) (fits : b.status.size < 2^64) :
    ∃ q, ∀ k ≥ q, «Builder::handle_side_effects$fuel» (m := Option) k b = some ((),afterAdded b) := by
  obtain ⟨q,run⟩ := update_added r b 0 b.ssa.added.size.toUInt64 _ rfl fits
  refine ⟨q+effectEntryDepth,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show effectEntryDepth ≤ k by omega)
  exact run m (by omega)

def checkedDest (b : Builder) (dest : UInt32) :=
  let valid := «Builder::valid_block» b dest
  {b with error := valid.2.error, f := valid.2.f}

def commitSeal (b : Builder) (dest : UInt32) :=
  let result := sealedResult (cleared b.ssa) b.f dest
  {b with ssa := result.2.1, f := result.2.2}

def sealBuilder (b : Builder) (dest : UInt32) :=
  if !«Builder::ok» b then b
  else if !(«Builder::valid_block» b dest).1 then checkedDest b dest
  else afterAdded (commitSeal (checkedDest b dest) dest)

abbrev sealBuilderDepth : Nat := 6

theorem seal_builder (r : Resolver) (b : Builder) (dest : UInt32)
    (ready : «Builder::ok» b = true → («Builder::valid_block» b dest).1 = true →
      CanSeal (cleared b.ssa) (checkedDest b dest).f dest)
    (fits : b.status.size < 2^64) :
    ∃ q, ∀ k ≥ q, «Builder::seal_block$fuel» (m := Option) k b dest =
      some ((),sealBuilder b dest) := by
  cases ok : «Builder::ok» b
  · refine ⟨sealBuilderDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' hk
    simp only [sealBuilder,«Builder::seal_block$fuel»,«$block_Builder::seal_block_0$fuel»,
      ok,Bool.not_false,ite_true]
    rfl
  cases valid : («Builder::valid_block» b dest).1
  · refine ⟨sealBuilderDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' hk
    simp only [sealBuilder,«Builder::seal_block$fuel»,«$block_Builder::seal_block_0$fuel»,
      «$block_Builder::seal_block_2$fuel»,«$block_Builder::seal_block_3$fuel»,
      ok,valid,Bool.not_false,Bool.not_true,Bool.false_eq_true,ite_false,ite_true]
    rfl
  obtain ⟨q,run⟩ := seal_ssa r (cleared b.ssa) (checkedDest b dest).f dest (ready ok valid)
  obtain ⟨p,update⟩ := after_added r (commitSeal (checkedDest b dest) dest) fits
  refine ⟨max p q+sealBuilderDepth,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show sealBuilderDepth ≤ k by omega)
  have made := run m (by omega)
  have done := update m (by omega)
  simp only [sealBuilder,«Builder::seal_block$fuel»,«$block_Builder::seal_block_0$fuel»,
    «$block_Builder::seal_block_2$fuel»,«$block_Builder::seal_block_3$fuel»,
    «$block_Builder::seal_block_5$fuel»,«$block_Builder::seal_block_6$fuel»,
    ok,valid,Bool.not_true,Bool.false_eq_true,ite_false]
  simp only [commitSeal,checkedDest,cleared] at made done ⊢
  simp only [made,Option.bind_eq_bind,Option.bind_some,done]
  rfl

theorem no_incoming (s : Ssa) (f : Func) (dest sentinel var : UInt32)
    (none : predCount s dest = 0) (space : s.results.size < 2^64) :
    runIncoming s f dest sentinel var =
      ((missingValue f sentinel dest).1,{s with added := s.added.push dest},
        linkAlias (removedParam (missingValue f sentinel dest).2 sentinel) sentinel
          (missingValue f sentinel dest).1) := by
  have empty : collected s dest (incoming s f dest var) = s := by
    rw [collected,none]
    rfl
  have start : (predStart s dest).toNat = s.results.size := by
    rw [predStart,none,UInt64.sub_zero]
    exact Nat.mod_eq_of_lt space
  rw [runIncoming,empty,lookupResult]
  simp only [none,UInt64.toNat_zero,tally,finishTally,Bool.not_false,ite_true,missingLookup,start,
    Array.extract_size]

theorem source_reads (s : Ssa) (f : Func) (dest : UInt32) (row : Vesper.List) (i : UInt64) (n : Nat)
    (none : predCount s dest = 0) (space : s.results.size < 2^64)
    (idle : s.call_kind.size = 0) (a : s.call_a.size = 0) (b : s.call_b.size = 0) :
    DirectReads s f dest row i n := by
  induction n generalizing s f i with
  | zero => exact True.intro
  | succ n ih =>
    rw [DirectReads]
    constructor
    · exact ⟨idle,a,b,by simpa [none] using space,fun j lt => by simp [none] at lt⟩
    · simp only [nextIncoming,no_incoming _ _ _ _ _ none space]
      exact ih _ _ _ none space idle a b

theorem source_ready (s : Ssa) (f : Func) (dest : UInt32)
    (none : predCount s dest = 0) (space : s.results.size < 2^64)
    (idle : s.call_kind.size = 0) (a : s.call_a.size = 0) (b : s.call_b.size = 0) :
    CanSeal s f dest := by
  intro _
  unfold startSeal
  simp only
  split <;> exact source_reads _ _ _ _ _ _ none space idle a b

theorem seal_source (r : Resolver) (b : Builder) (dest : UInt32)
    (none : predCount b.ssa dest = 0) (space : b.ssa.results.size < 2^64)
    (idle : b.ssa.call_kind.size = 0) (a : b.ssa.call_a.size = 0) (args : b.ssa.call_b.size = 0)
    (fits : b.status.size < 2^64) :
    ∃ q, ∀ k ≥ q, «Builder::seal_block$fuel» (m := Option) k b dest =
      some ((),sealBuilder b dest) :=
  seal_builder r b dest (fun _ _ => source_ready _ _ _ none space idle a args) fits

end Resumption.Vesper.Temporaries
