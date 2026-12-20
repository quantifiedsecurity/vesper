namespace Resumption.Vesper.Temporaries
open Transfer

abbrev aliasKind : UInt32 := 2
abbrev aliasExitDepth : Nat := 2
abbrev aliasStepDepth : Nat := 7

def followAlias (f : Func) (v : UInt32) : Nat → UInt32
  | 0 => v
  | n+1 =>
    let x := «Func::val» f v
    if x.kind != aliasKind || x.a == invalid then v else followAlias f x.a n

def aliasTarget (f : Func) (v : UInt32) := followAlias f v f.vals.size.toUInt64.toNat

theorem alias_loop (f : Func) (v : UInt32) (i stop : UInt64) (n : Nat)
    (left : stop.toNat - i.toNat = n) :
    ∃ q, ∀ k ≥ q, «$block_Func::resolve_1$fuel» (m := Option) k i stop v f =
      some (followAlias f v n) := by
  induction n generalizing v i with
  | zero =>
    have done : ¬i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    refine ⟨aliasExitDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' hk
    simp only [«$block_Func::resolve_1$fuel»,decide_eq_false done,Bool.false_eq_true,ite_false]
    rfl
  | succ n ih =>
    have more : i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    have inc : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := stop.toNat_lt; omega)]
    obtain ⟨q,run⟩ := ih («Func::val» f v).a (i+1) (by omega)
    refine ⟨q+aliasStepDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show aliasStepDepth ≤ k by omega)
    have sentinel : (4294967295 : UInt32) = invalid := rfl
    cases kind : («Func::val» f v).kind != aliasKind <;>
      cases null : («Func::val» f v).a == invalid <;>
      simp only [followAlias,«$block_Func::resolve_1$fuel»,«$block_Func::resolve_2$fuel»,
        «$block_Func::resolve_4$fuel»,«$block_Func::resolve_5$fuel»,«$block_Func::resolve_6$fuel»,
        «$block_Func::resolve_8$fuel»,«$block_Func::resolve_9$fuel»,«$block_Func::resolve_11$fuel»,
        decide_eq_true more,sentinel,kind,null,Bool.false_eq_true,Bool.false_or,Bool.true_or,ite_true,ite_false]
    · exact run m (by omega)
    all_goals rfl

theorem alias_target (f : Func) (v : UInt32) :
    ∃ q, ∀ k ≥ q, «Func::resolve$fuel» (m := Option) k f v = some (aliasTarget f v) := by
  obtain ⟨q,run⟩ := alias_loop f v 0 f.vals.size.toUInt64 _ rfl
  refine ⟨q+aliasExitDepth,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show aliasExitDepth ≤ k by omega)
  exact run m (by omega)

def linkAlias (f : Func) (dest src : UInt32) : Func :=
  let old := «Func::val» f dest
  let block := if old.kind == paramKind then old.a else old.b
  («Func::put_val» f dest ⟨aliasKind,aliasTarget f src,block,old.ty⟩).2

theorem link_alias (f : Func) (dest src : UInt32) :
    ∃ q, ∀ k ≥ q, «Func::change_to_alias$fuel» (m := Option) k f dest src =
      some ((),linkAlias f dest src) := by
  obtain ⟨q,run⟩ := alias_target f src
  refine ⟨q+1,?_⟩
  rintro (_|m) hk
  · omega
  cases kind : («Func::val» f dest).kind == paramKind <;>
    simp only [«Func::change_to_alias$fuel»,run m (by omega),linkAlias,kind,
      Bool.false_eq_true,ite_false,ite_true] <;> rfl

theorem finish_same (s : Ssa) (f : Func) (start : UInt64) (pred sentinel : UInt32) :
    ∃ q, ∀ k ≥ q, «$block_Ssa::finish_predecessors_lookup_23$fuel» (m := Option)
      k start pred f s sentinel = some (pred,{s with results := s.results.extract 0 start.toNat},
        linkAlias (removedParam f sentinel) sentinel pred) := by
  obtain ⟨q,run⟩ := remove_param f sentinel
  obtain ⟨p,link⟩ := link_alias (removedParam f sentinel) sentinel pred
  refine ⟨max p q+1,?_⟩
  rintro (_|m) hk
  · omega
  simp only [«$block_Ssa::finish_predecessors_lookup_23$fuel»,run m (by omega),
    Option.bind_eq_bind,Option.bind_some,link m (by omega)]
  rfl

end Resumption.Vesper.Temporaries
