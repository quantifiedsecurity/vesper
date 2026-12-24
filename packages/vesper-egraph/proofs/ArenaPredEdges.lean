namespace Resumption.Vesper.Temporaries
open Transfer

def edgeList (row : Dest) : Vesper.List := ⟨row.a0,row.an⟩

def installEdge (f : Func) (b : UInt32) (row : Dest) (args : Vesper.List × I) :=
  {f with dests := f.dests.setIfInBounds (w b).toNat {row with a0 := args.1.l0, an := args.1.ln},
          args := args.2}

def growEdge (f : Func) (b v : UInt32) :=
  let row := «Func::dest» f b
  installEdge f b row (addPred f.args (edgeList row) v)

theorem relocate_args (f : Func) (b v : UInt32) (row : Dest) (i stop start : UInt64)
    (n : Nat) (count : i.toNat + n = stop.toNat) :
    ∃ q, ∀ k ≥ q, «$block_Func::append_dest_arg_7$fuel» (m := Option) k i stop start row b f v =
      some ((),installEdge f b row
        (appended (copyPreds f.args (edgeList row) i n) (edgeList row) (n32 start) v)) := by
  induction n generalizing i f with
  | zero =>
    have done : ¬ i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    refine ⟨relocationTail,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' hk
    simp only [«$block_Func::append_dest_arg_7$fuel»,«$block_Func::append_dest_arg_9$fuel»,
      «$block_Func::append_dest_arg_6$fuel»,«$block_Func::append_dest_arg_3$fuel»,
      decide_eq_false done,Bool.false_eq_true,ite_false]
    rfl
  | succ n ih =>
    have more : i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    have inc : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := stop.toNat_lt; omega)]
    let next := {f with args := copyPred f.args (edgeList row) i}
    obtain ⟨q,run⟩ := ih next (i+1) (by omega)
    refine ⟨q+relocationStep,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show relocationStep ≤ k by omega)
    simp only [«$block_Func::append_dest_arg_7$fuel»,«$block_Func::append_dest_arg_8$fuel»,
      «$block_Func::append_dest_arg_10$fuel»,decide_eq_true more,ite_true]
    exact run m (by omega)

theorem append_edge (f : Func) (b v : UInt32) :
    ∃ q, ∀ k ≥ q, «Func::append_dest_arg$fuel» (m := Option) k f b v =
      some ((),growEdge f b v) := by
  let row := «Func::dest» f b
  obtain ⟨q,run⟩ := relocate_args f b v row 0 (w row.an) f.args.size.toUInt64
    (w row.an).toNat (by simp)
  refine ⟨q+paramDirect,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show paramDirect ≤ k by omega)
  cases zero : row.an == 0 <;>
    cases move : w row.a0 + w row.an != f.args.size.toUInt64 <;>
    simp only [«Func::append_dest_arg$fuel»,«$block_Func::append_dest_arg_0$fuel»,
      «$block_Func::append_dest_arg_1$fuel»,«$block_Func::append_dest_arg_2$fuel»,
      «$block_Func::append_dest_arg_4$fuel»,«$block_Func::append_dest_arg_5$fuel»,
      growEdge,edgeList,addPred,← show row = «Func::dest» f b from rfl,
      zero,move,Bool.false_eq_true,ite_false,ite_true]
  all_goals first | rfl | exact run (m+2) (by omega)

theorem edge_sequence (f : Func) (b v : UInt32)
    (inside : (w b).toNat < f.dests.size) (space : f.args.size < 2^32) :
    let row := «Func::dest» f b
    let g := growEdge f b v
    row.an.toNat+1 < 2^32 →
    (row.an ≠ 0 → row.a0.toNat + row.an.toNat ≤ f.args.size) →
      PredSequence f.args (edgeList row) v (edgeList («Func::dest» g b),g.args) := by
  intro row g count valid
  let out := addPred f.args (edgeList row) v
  have stored : «Func::dest» g b = {row with a0 := out.1.l0, an := out.1.ln} := by
    simp only [g,growEdge,installEdge,«Func::dest»,«$block_Func::dest_0»,
      Array.getElem?_setIfInBounds_self_of_lt inside]
    rfl
  rw [stored]
  exact pred_add f.args (edgeList row) v space count valid

def sendEdge (f : Func) (branch v dest : UInt32) (i : UInt64) :=
  let id := «Func::dest_id» f branch (n32 i)
  if («Func::dest» f id).block == dest then growEdge f id v else f

def sendEdges (f : Func) (branch v dest : UInt32) (i : UInt64) : Nat → Func
  | 0 => f
  | n+1 => sendEdges (sendEdge f branch v dest i) branch v dest (i+1) n

abbrev edgeEndDepth : Nat := 3
abbrev edgeStepDepth : Nat := 5
abbrev edgeAppendDepth : Nat := 2

theorem send_edges (s : Ssa) (f : Func) (branch v dest sentinel : UInt32)
    (i stop d bound start : UInt64) (n : Nat) (left : bound.toNat - d.toNat = n)
    (out : UInt32 × Ssa × Func)
    (next : ∃ q, ∀ k ≥ q, «$block_Ssa::finish_predecessors_lookup_27$fuel» (m := Option)
      k (i+1) stop start dest (sendEdges f branch v dest d n) s sentinel = some out) :
    ∃ q, ∀ k ≥ q, «$block_Ssa::finish_predecessors_lookup_30$fuel» (m := Option)
      k i stop d bound start branch v dest f s sentinel = some out := by
  induction n generalizing d f with
  | zero =>
    have done : ¬d < bound := by rw [UInt64.lt_iff_toNat_lt]; omega
    obtain ⟨q,run⟩ := next
    refine ⟨q+edgeEndDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show edgeEndDepth ≤ k by omega)
    simp only [«$block_Ssa::finish_predecessors_lookup_30$fuel»,«$block_Ssa::finish_predecessors_lookup_32$fuel»,
      «$block_Ssa::finish_predecessors_lookup_37$fuel»,decide_eq_false done,Bool.false_eq_true,ite_false]
    exact run m (by omega)
  | succ n ih =>
    obtain ⟨more,step⟩ := pool_index d bound n left
    obtain ⟨q,run⟩ := ih (sendEdge f branch v dest d) (d+1) step next
    obtain ⟨p,append⟩ := append_edge f («Func::dest_id» f branch (n32 d)) v
    refine ⟨max p q+edgeStepDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show edgeStepDepth ≤ k by omega)
    cases matchDest : («Func::dest» f («Func::dest_id» f branch (n32 d))).block == dest <;>
      simp only [sendEdge,«$block_Ssa::finish_predecessors_lookup_30$fuel»,
        «$block_Ssa::finish_predecessors_lookup_31$fuel»,
        «$block_Ssa::finish_predecessors_lookup_33$fuel»,
        «$block_Ssa::finish_predecessors_lookup_34$fuel»,
        «$block_Ssa::finish_predecessors_lookup_35$fuel»,
        «$block_Ssa::finish_predecessors_lookup_36$fuel»,
        decide_eq_true more,matchDest,Bool.false_eq_true,ite_false,ite_true,
        append (m+edgeAppendDepth) (by omega),Option.bind_eq_bind,Option.bind_some] at run ⊢ <;>
      exact run m (by omega)

def sendPred (s : Ssa) (f : Func) (dest : UInt32) (start i : UInt64) :=
  let branch := «Ssa::pred» s dest (n32 i)
  sendEdges f branch (u32_at s.results (start+i)) dest 0 (w («Func::ndests» f branch)).toNat

def sendPreds (s : Ssa) (f : Func) (dest : UInt32) (start i : UInt64) : Nat → Func
  | 0 => f
  | n+1 => sendPreds s (sendPred s f dest start i) dest start (i+1) n

abbrev predSendDepth : Nat := 2
abbrev predStopDepth : Nat := 2

theorem send_preds (s : Ssa) (f : Func) (dest sentinel : UInt32) (start i stop : UInt64)
    (n : Nat) (left : stop.toNat - i.toNat = n) :
    ∃ q, ∀ k ≥ q, «$block_Ssa::finish_predecessors_lookup_27$fuel» (m := Option)
      k i stop start dest f s sentinel = some (sentinel,{s with results := s.results.extract 0 start.toNat},
        sendPreds s f dest start i n) := by
  induction n generalizing f i with
  | zero =>
    have done : ¬i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    refine ⟨predStopDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' hk
    simp only [«$block_Ssa::finish_predecessors_lookup_27$fuel»,decide_eq_false done,Bool.false_eq_true,ite_false]
    rfl
  | succ n ih =>
    obtain ⟨more,step⟩ := pool_index i stop n left
    let branch := «Ssa::pred» s dest (n32 i)
    let bound := w («Func::ndests» f branch)
    obtain ⟨q,run⟩ := send_edges s f branch (u32_at s.results (start+i)) dest sentinel i stop
      0 bound start bound.toNat rfl _ (ih (sendPred s f dest start i) (i+1) step)
    refine ⟨q+predSendDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show predSendDepth ≤ k by omega)
    simp only [«$block_Ssa::finish_predecessors_lookup_27$fuel»,«$block_Ssa::finish_predecessors_lookup_28$fuel»,decide_eq_true more,ite_true]
    exact run m (by omega)

def finishTally (s : Ssa) (f : Func) (sentinel dest : UInt32) (start stop : UInt64)
    (z : PredTally) :=
  let restored := {s with results := s.results.extract 0 start.toNat}
  if !z.seen then missingLookup s f sentinel dest start
  else if z.same then (z.value,restored,linkAlias (removedParam f sentinel) sentinel z.value)
  else (sentinel,restored,sendPreds s f dest start 0 stop.toNat)

abbrev conflictDepth : Nat := 9

theorem finish_tally (s : Ssa) (f : Func) (sentinel dest : UInt32) (start stop scratch : UInt64)
    (z : PredTally) :
    ∃ q, ∀ k ≥ q, «$block_Ssa::finish_predecessors_lookup_41$fuel» (m := Option)
      k start (toPhi z) scratch stop dest f s sentinel =
      some (finishTally s f sentinel dest start stop z) := by
  cases z with
  | mk v same seen =>
    cases seen
    · exact finish_missing s f sentinel dest v start stop scratch same
    cases same
    · obtain ⟨q,run⟩ := send_preds s f dest sentinel start 0 stop stop.toNat rfl
      refine ⟨q+conflictDepth,?_⟩
      intro k hk
      obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show conflictDepth ≤ k by omega)
      cases mark : scratch != 0 <;>
        simp only [«$block_Ssa::finish_predecessors_lookup_41$fuel»,
          «$block_Ssa::finish_predecessors_lookup_43$fuel»,
          «$block_Ssa::finish_predecessors_lookup_44$fuel»,
          «$block_Ssa::finish_predecessors_lookup_45$fuel»,
          «$block_Ssa::finish_predecessors_lookup_46$fuel»,
          «$block_Ssa::finish_predecessors_lookup_19$fuel»,
          «$block_Ssa::finish_predecessors_lookup_24$fuel»,
          «$block_Ssa::finish_predecessors_lookup_25$fuel»,
          toPhi,mark,Bool.not_true,Bool.false_eq_true,ite_false,ite_true] <;>
        exact run _ (by omega)
    · obtain ⟨q,run⟩ := finish_same s f start v sentinel
      refine ⟨q+commonDepth,?_⟩
      intro k hk
      obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show commonDepth ≤ k by omega)
      cases mark : scratch != 0 <;>
        simp only [«$block_Ssa::finish_predecessors_lookup_41$fuel»,
          «$block_Ssa::finish_predecessors_lookup_43$fuel»,
          «$block_Ssa::finish_predecessors_lookup_44$fuel»,
          «$block_Ssa::finish_predecessors_lookup_45$fuel»,
          «$block_Ssa::finish_predecessors_lookup_46$fuel»,
          «$block_Ssa::finish_predecessors_lookup_19$fuel»,
          toPhi,mark,Bool.not_true,Bool.false_eq_true,ite_false,ite_true] <;>
        exact run _ (by omega)

def lookupResult (s : Ssa) (f : Func) (sentinel dest : UInt32) :=
  let start := predStart s dest
  let stop := predCount s dest
  finishTally s f sentinel dest start stop
    (tally s f start sentinel ⟨invalid,true,false⟩ 0 stop.toNat)

theorem lookup_result (s : Ssa) (f : Func) (sentinel dest : UInt32) :
    ∃ q, ∀ k ≥ q, «Ssa::finish_predecessors_lookup$fuel» (m := Option) k s f sentinel dest =
      some (lookupResult s f sentinel dest) := by
  let start := predStart s dest
  let stop := predCount s dest
  obtain ⟨q,run⟩ := tally_loop s f dest sentinel start 0 stop stage2_heap_mark
    ⟨invalid,true,false⟩ stop.toNat rfl (lookupResult s f sentinel dest)
    (finish_tally s f sentinel dest start stop stage2_heap_mark _)
  refine ⟨q+lookupDepth,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show lookupDepth ≤ k by omega)
  exact run m (by omega)

def FitsTally (a : PredTally) (target : UInt32) :=
  a.seen = true → a.same = true ∧ a.value = target

theorem fits_step (a : PredTally) (sentinel v target : UInt32)
    (ok : FitsTally (includePred a sentinel v) target) :
    FitsTally a target ∧ (v = sentinel ∨ v = target) := by
  by_cases self : v = sentinel
  · exact ⟨by simpa [includePred,self] using ok,.inl self⟩
  cases seen : a.seen
  · simp [FitsTally,includePred,self,seen] at ok
    exact ⟨by simp [FitsTally,seen],.inr ok.2⟩
  by_cases eq : v = a.value
  · have prior : FitsTally a target := by simpa [includePred,self,seen,eq] using ok
    exact ⟨prior,.inr (eq.trans (prior seen).2)⟩
  · simp [FitsTally,includePred,self,seen,eq] at ok

theorem fits_scan (s : Ssa) (f : Func) (sentinel target : UInt32) (start i stop : UInt64)
    (a : PredTally) (n : Nat) (left : stop.toNat - i.toNat = n)
    (ok : FitsTally (tally s f start sentinel a i n) target) :
    FitsTally a target ∧ ∀ j : UInt64, i.toNat ≤ j.toNat → j.toNat < stop.toNat →
      resultValue s f start j = sentinel ∨ resultValue s f start j = target := by
  induction n generalizing i a with
  | zero => exact ⟨ok,fun j lo hi => by omega⟩
  | succ n ih =>
    obtain ⟨_,step⟩ := pool_index i stop n left
    obtain ⟨prior,all⟩ := ih (i+1) (includePred a sentinel (resultValue s f start i)) step ok
    obtain ⟨before,head⟩ := fits_step _ _ _ _ prior
    refine ⟨before,?_⟩
    intro j lo hi
    by_cases eq : j.toNat = i.toNat
    · rw [UInt64.toNat_inj.mp eq]; exact head
    · have inc : (i+1).toNat = i.toNat+1 := by
        rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := stop.toNat_lt; omega)]
      exact all j (by omega) hi

theorem lookup_conflict (s : Ssa) (f : Func) (sentinel dest : UInt32) (i j : UInt64)
    (li : i.toNat < (predCount s dest).toNat) (lj : j.toNat < (predCount s dest).toNat)
    (a : resultValue s f (predStart s dest) i ≠ sentinel)
    (b : resultValue s f (predStart s dest) j ≠ sentinel)
    (ne : resultValue s f (predStart s dest) i ≠ resultValue s f (predStart s dest) j) :
    ∃ q, ∀ k ≥ q, «Ssa::finish_predecessors_lookup$fuel» (m := Option) k s f sentinel dest =
      some (sentinel,{s with results := s.results.extract 0 (predStart s dest).toNat},
        sendPreds s f dest (predStart s dest) 0 (predCount s dest).toNat) := by
  let start := predStart s dest
  let stop := predCount s dest
  let z := tally s f start sentinel ⟨invalid,true,false⟩ 0 stop.toNat
  have bad : ¬FitsTally z z.value := by
    intro ok
    have all := (fits_scan s f sentinel z.value start 0 stop ⟨invalid,true,false⟩ stop.toNat rfl ok).2
    exact ne (((all i (Nat.zero_le _) li).resolve_left a).trans
      ((all j (Nat.zero_le _) lj).resolve_left b).symm)
  have seen : z.seen = true := by
    cases tag : z.seen
    · exact False.elim (bad (by simp [FitsTally,tag]))
    · rfl
  have diff : z.same = false := by
    cases tag : z.same
    · rfl
    · exact False.elim (bad (fun _ => ⟨tag,rfl⟩))
  have run := lookup_result s f sentinel dest
  change ∃ q, ∀ k ≥ q, _ = some (finishTally s f sentinel dest start stop z) at run
  simp only [finishTally,seen,diff,Bool.not_true,Bool.false_eq_true,ite_false] at run
  exact run

theorem queue_conflict (r : Resolver) (s : Ssa) (f : Func) (dest sentinel var ty : UInt32)
    (values : Nat → UInt32) (idle : s.call_kind.size = 0) (a : s.call_a.size = 0) (b : s.call_b.size = 0)
    (space : s.results.size + (predCount s dest).toNat < 2^64)
    (hits : ∀ j < (predCount s dest).toNat,
      valueAt s (edgeKey s f dest var j) = values j ∧ values j ≠ invalid)
    (i j : UInt64) (li : i.toNat < (predCount s dest).toNat) (lj : j.toNat < (predCount s dest).toNat)
    (vi : aliasTarget f (values i.toNat) ≠ sentinel) (vj : aliasTarget f (values j.toNat) ≠ sentinel)
    (ne : aliasTarget f (values i.toNat) ≠ aliasTarget f (values j.toNat)) :
    ∃ q, ∀ k ≥ q, (do
      let (_,queued) ← «Ssa::begin_predecessors_lookup$fuel» (m := Option) k s sentinel dest
      «Ssa::run_state_machine$fuel» (m := Option) k queued f var ty) =
      some (sentinel,s,sendPreds (collected s dest values) f dest s.results.size.toUInt64 0
        (predCount s dest).toNat) := by
  apply queue_result r s f dest sentinel var ty sentinel values idle a b hits s _ idle (by omega)
  have left := collected_value s f dest values space i li
  have right := collected_value s f dest values space j lj
  have run := lookup_conflict (collected s dest values) f sentinel dest i j li lj
    (by rw [left]; exact vi) (by rw [right]; exact vj) (by rw [left,right]; exact ne)
  rw [collected_start,show s.results.size.toUInt64.toNat = s.results.size from
    Nat.mod_eq_of_lt (by omega : s.results.size < 2^64)] at run
  simp only [collected,collect_trim] at run
  exact run

end Resumption.Vesper.Temporaries
