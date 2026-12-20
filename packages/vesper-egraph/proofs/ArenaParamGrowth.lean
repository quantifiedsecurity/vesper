namespace Resumption.Vesper.Temporaries
open Transfer

-- Parameter lists and predecessor lists use the same pool layout.
def paramList (row : BlockData) : Vesper.List := ⟨row.p0,row.pn⟩

def installParam (f : Func) (b ty : UInt32) (row : BlockData) (params : Vesper.List × I) :=
  {f with blocks := f.blocks.setIfInBounds (w b).toNat {row with p0 := params.1.l0, pn := params.1.ln},
          params := params.2, vals := f.vals.push ⟨paramKind,b,row.pn,ty⟩}

def growParams (f : Func) (b ty : UInt32) :=
  let row := «Func::blk» f b
  installParam f b ty row (addPred f.params (paramList row) (answerId f))

abbrev relocationTail : Nat := 4
abbrev relocationStep : Nat := 3

theorem relocate_params (f : Func) (b ty : UInt32) (row : BlockData) (i stop start : UInt64)
    (n : Nat) (count : i.toNat + n = stop.toNat) :
    ∃ q, ∀ k ≥ q, «$block_Func::append_param_7$fuel» (m := Option) k i stop start row b f ty =
      some (answerId f,installParam f b ty row
        (appended (copyPreds f.params (paramList row) i n) (paramList row) (n32 start) (answerId f))) := by
  induction n generalizing i f with
  | zero =>
    have done : ¬ i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    refine ⟨relocationTail,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' hk
    simp only [«$block_Func::append_param_7$fuel»,«$block_Func::append_param_9$fuel»,
      «$block_Func::append_param_6$fuel»,«$block_Func::append_param_3$fuel»,
      decide_eq_false done,Bool.false_eq_true,ite_false]
    rfl
  | succ n ih =>
    have more : i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    have inc : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := stop.toNat_lt; omega)]
    let next := {f with params := copyPred f.params (paramList row) i}
    obtain ⟨q,run⟩ := ih next (i+1) (by omega)
    refine ⟨q+relocationStep,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show relocationStep ≤ k by omega)
    simp only [«$block_Func::append_param_7$fuel»,«$block_Func::append_param_8$fuel»,
      «$block_Func::append_param_10$fuel»,decide_eq_true more,ite_true]
    exact run m (by omega)

abbrev paramPrefix : Nat := 4
abbrev paramDirect : Nat := paramPrefix + 2

theorem append_params (f : Func) (b ty : UInt32) :
    ∃ q, ∀ k ≥ q, «Func::append_param$fuel» (m := Option) k f b ty =
      some (answerId f,growParams f b ty) := by
  let row := «Func::blk» f b
  obtain ⟨q,run⟩ := relocate_params f b ty row 0 (w row.pn) f.params.size.toUInt64
    (w row.pn).toNat (by simp)
  refine ⟨q+paramDirect,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show paramDirect ≤ k by omega)
  cases zero : row.pn == 0 <;>
    cases move : w row.p0 + w row.pn != f.params.size.toUInt64 <;>
    simp only [«Func::append_param$fuel»,«$block_Func::append_param_0$fuel»,
      «$block_Func::append_param_1$fuel»,«$block_Func::append_param_2$fuel»,
      «$block_Func::append_param_4$fuel»,«$block_Func::append_param_5$fuel»,
      growParams,paramList,addPred,← show row = «Func::blk» f b from rfl,
      zero,move,Bool.false_eq_true,ite_false,ite_true]
  all_goals first | rfl | exact run (m+2) (by omega)

theorem parameter_sequence (f : Func) (b ty : UInt32)
    (inside : (w b).toNat < f.blocks.size) (space : f.params.size < 2^32) :
    let row := «Func::blk» f b
    let g := growParams f b ty
    row.pn.toNat+1 < 2^32 →
    (row.pn ≠ 0 → row.p0.toNat + row.pn.toNat ≤ f.params.size) →
      PredSequence f.params (paramList row) (answerId f) (paramList («Func::blk» g b),g.params) := by
  intro row g count valid
  let out := addPred f.params (paramList row) (answerId f)
  have stored : «Func::blk» g b = {row with p0 := out.1.l0, pn := out.1.ln} := by
    simp only [g,growParams,installParam,«Func::blk»,«$block_Func::blk_0»,
      Array.getElem?_setIfInBounds_self_of_lt inside]
    rfl
  rw [stored]
  exact pred_add f.params (paramList row) (answerId f) space count valid

end Resumption.Vesper.Temporaries
