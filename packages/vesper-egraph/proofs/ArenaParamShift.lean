namespace Resumption.Vesper.Temporaries
open Transfer

def shiftParam (f : Func) (row : BlockData) (i : UInt64) :=
  let next := u32_at f.params (w row.p0 + (i+1))
  let value := «Func::val» f next
  {f with params := f.params.setIfInBounds (w row.p0 + i).toNat next,
          vals := f.vals.setIfInBounds (w next).toNat {value with b := n32 i}}

def shiftParams (f : Func) (row : BlockData) (i : UInt64) : Nat → Func
  | 0 => f
  | n+1 => shiftParams (shiftParam f row i) row (i+1) n

def shorter (f : Func) (b : UInt32) (row : BlockData) :=
  {f with blocks := f.blocks.setIfInBounds (w b).toNat {row with pn := row.pn-1}}

abbrev shiftExitDepth : Nat := 2
abbrev shiftStepDepth : Nat := 3
abbrev shiftEntryDepth : Nat := 4

theorem shift_loop (f : Func) (row : BlockData) (b : UInt32) (i : UInt64)
    (n : Nat) (left : (w (row.pn-1)).toNat - i.toNat = n) :
    ∃ q, ∀ k ≥ q, «$block_Func::remove_param_5$fuel» (m := Option)
      k i (w (row.pn-1)) b row (row.pn-1) f =
      some ((),shorter (shiftParams f row i n) b row) := by
  induction n generalizing f i with
  | zero =>
    have done : ¬i < w (row.pn-1) := by rw [UInt64.lt_iff_toNat_lt]; omega
    refine ⟨shiftExitDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' hk
    simp only [«$block_Func::remove_param_5$fuel»,«$block_Func::remove_param_7$fuel»,
      decide_eq_false done,Bool.false_eq_true,ite_false]
    rfl
  | succ n ih =>
    have more : i < w (row.pn-1) := by rw [UInt64.lt_iff_toNat_lt]; omega
    have inc : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := (w (row.pn-1)).toNat_lt; omega)]
    obtain ⟨q,run⟩ := ih (shiftParam f row i) (i+1) (by omega)
    refine ⟨q+shiftStepDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show shiftStepDepth ≤ k by omega)
    simp only [«$block_Func::remove_param_5$fuel»,«$block_Func::remove_param_6$fuel»,
      «$block_Func::remove_param_8$fuel»,decide_eq_true more,ite_true]
    exact run m (by omega)

def removedParam (f : Func) (v : UInt32) :=
  let x := «Func::val» f v
  let row := «Func::blk» f x.a
  if x.kind != paramKind then f
  else shorter (shiftParams f row (w x.b) ((w (row.pn-1)).toNat - (w x.b).toNat)) x.a row

theorem remove_param (f : Func) (v : UInt32) :
    ∃ q, ∀ k ≥ q, «Func::remove_param$fuel» (m := Option) k f v = some ((),removedParam f v) := by
  let x := «Func::val» f v
  obtain ⟨q,run⟩ := shift_loop f («Func::blk» f x.a) x.a (w x.b) _ rfl
  refine ⟨q+shiftEntryDepth,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show shiftEntryDepth ≤ k by omega)
  cases test : («Func::val» f v).kind != 1 <;>
    simp only [«Func::remove_param$fuel»,«$block_Func::remove_param_0$fuel»,
      «$block_Func::remove_param_1$fuel»,«$block_Func::remove_param_2$fuel»,
      «$block_Func::remove_param_3$fuel»,removedParam,paramKind,test,Bool.false_eq_true,ite_false,ite_true]
  · exact run m (by omega)
  · rfl

theorem shifted_entries (f : Func) (row : BlockData) (i : UInt64) (n : Nat)
    (safe : (w row.p0).toNat + i.toNat + n < 2^64)
    (space : (w row.p0).toNat + i.toNat + n ≤ f.params.size) (j : Nat) :
    let start := (w row.p0).toNat + i.toNat
    inputAt (shiftParams f row i n).params j =
      if start ≤ j ∧ j < start+n then inputAt f.params (j+1) else inputAt f.params j := by
  induction n generalizing f i with
  | zero =>
    simp only [shiftParams,Nat.add_zero]
    split <;> first | omega | rfl
  | succ n ih =>
    let start := (w row.p0).toNat + i.toNat
    have inc : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by omega)]
    have here : (w row.p0+i).toNat = start := by
      rw [UInt64.toNat_add,Nat.mod_eq_of_lt (by omega)]
    have next : (w row.p0+(i+1)).toNat = start+1 := by
      rw [UInt64.toNat_add,inc,Nat.mod_eq_of_lt (by omega),← Nat.add_assoc]
    have size : (shiftParam f row i).params.size = f.params.size := Array.size_setIfInBounds
    rw [shiftParams,ih _ _ (by omega) (by omega)]
    dsimp only
    have moved : inputAt (shiftParam f row i).params start = inputAt f.params (start+1) := by
      have inside : start < f.params.size := by unfold start; omega
      simp only [shiftParam,access_at,next,here,inputAt,Array.getElem?_setIfInBounds_self_of_lt inside]
      rfl
    have same (k : Nat) (ne : start ≠ k) : inputAt (shiftParam f row i).params k = inputAt f.params k := by
      simp only [shiftParam,inputAt,here,Array.getElem?_setIfInBounds_ne ne]
    split <;> split
    · apply same; unfold start; omega
    · omega
    · have eq : j = start := by unfold start; omega
      rw [eq,moved]
    · apply same; unfold start; omega

end Resumption.Vesper.Temporaries
