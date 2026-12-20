namespace Resumption.Vesper.Temporaries
open Transfer

abbrev lookupCall : UInt32 := 0
abbrev finishCall : UInt32 := 1

def pushCall (s : Ssa) (kind a b : UInt32) :=
  {s with call_kind := s.call_kind.push kind, call_a := s.call_a.push a, call_b := s.call_b.push b}

theorem push_call_exact (s : Ssa) (kind a b : UInt32) :
    «Ssa::push_call» s kind a b = ((),pushCall s kind a b) := by rfl

def pendingCalls (s : Ssa) (dest : UInt32) : Nat → Ssa
  | 0 => s
  | n+1 => pendingCalls (pushCall s lookupCall («Ssa::pred» s dest (n32 n.toUInt64)) 0) dest n

abbrev beginStopDepth : Nat := 2
abbrev beginStepDepth : Nat := 3
abbrev beginEntryDepth : Nat := 2

theorem queue_loop (s : Ssa) (dest count : UInt32) (i : UInt64)
    (n : Nat) (left : i.toNat + n = (w count).toNat) :
    ∃ q, ∀ k ≥ q, «$block_Ssa::begin_predecessors_lookup_1$fuel» (m := Option) k i (w count) count dest s =
      some ((),pendingCalls s dest n) := by
  induction n generalizing s i with
  | zero =>
    have done : ¬i < w count := by rw [UInt64.lt_iff_toNat_lt]; omega
    refine ⟨beginStopDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' hk
    simp only [«$block_Ssa::begin_predecessors_lookup_1$fuel»,
      «$block_Ssa::begin_predecessors_lookup_3$fuel»,decide_eq_false done,Bool.false_eq_true,ite_false]
    rfl
  | succ n ih =>
    have more : i < w count := by rw [UInt64.lt_iff_toNat_lt]; omega
    have inc : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := (w count).toNat_lt; omega)]
    have back : w count - 1 - i = n.toUInt64 := by
      have eq : w count = i + n.toUInt64 + 1 := by
        apply UInt64.toNat_inj.mp
        have := (w count).toNat_lt
        have small : n.toUInt64.toNat = n := Nat.mod_eq_of_lt (by omega : n < 2^64)
        rw [UInt64.toNat_add,UInt64.toNat_add,small,UInt64.toNat_one]
        rw [Nat.mod_eq_of_lt (by omega : i.toNat + n < 2^64),Nat.mod_eq_of_lt (by omega)]
        omega
      rw [eq,UInt64.add_sub_cancel,UInt64.add_comm,UInt64.add_sub_cancel]
    let next := pushCall s lookupCall («Ssa::pred» s dest (n32 n.toUInt64)) 0
    obtain ⟨q,run⟩ := ih next (i+1) (by omega)
    refine ⟨q+beginStepDepth,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show beginStepDepth ≤ k by omega)
    simp only [«$block_Ssa::begin_predecessors_lookup_1$fuel»,
      «$block_Ssa::begin_predecessors_lookup_2$fuel»,«$block_Ssa::begin_predecessors_lookup_4$fuel»,
      decide_eq_true more,ite_true,back,push_call_exact]
    exact run m (by omega)

theorem queue_begin (s : Ssa) (sentinel dest : UInt32) :
    ∃ q, ∀ k ≥ q, «Ssa::begin_predecessors_lookup$fuel» (m := Option) k s sentinel dest =
      some ((),pendingCalls (pushCall s finishCall sentinel dest) dest (w («Ssa::npreds» s dest)).toNat) := by
  obtain ⟨q,run⟩ := queue_loop (pushCall s finishCall sentinel dest) dest («Ssa::npreds» s dest)
    0 (w («Ssa::npreds» s dest)).toNat (by simp)
  refine ⟨q+beginEntryDepth,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ := Nat.exists_eq_add_of_le' (show beginEntryDepth ≤ k by omega)
  simp only [«Ssa::begin_predecessors_lookup$fuel»,«$block_Ssa::begin_predecessors_lookup_0$fuel»,push_call_exact]
  exact run m (by omega)

theorem queue_shape (s : Ssa) (dest : UInt32) (n : Nat) :
    let out := pendingCalls s dest n
    out.call_kind.size = s.call_kind.size + n ∧
    out.call_a.size = s.call_a.size + n ∧ out.call_b.size = s.call_b.size + n ∧
    (∀ i : Nat, i < s.call_kind.size → out.call_kind[i]? = s.call_kind[i]?) ∧
    (∀ i : Nat, i < s.call_a.size → out.call_a[i]? = s.call_a[i]?) ∧
    (∀ i : Nat, i < s.call_b.size → out.call_b[i]? = s.call_b[i]?) ∧
    ∀ i : Nat, i < n →
      out.call_kind[s.call_kind.size + i]? = some lookupCall ∧
      out.call_a[s.call_a.size + i]? = some («Ssa::pred» s dest (n32 (n-1-i).toUInt64)) ∧
      out.call_b[s.call_b.size + i]? = some 0 := by
  induction n generalizing s with
  | zero =>
    simp [pendingCalls]
  | succ n ih =>
    let next := pushCall s lookupCall («Ssa::pred» s dest (n32 n.toUInt64)) 0
    obtain ⟨hk,ha,hb,pk,pa,pb,added⟩ := ih next
    rw [pendingCalls]
    refine ⟨?_,?_,?_,?_,?_,?_,?_⟩
    · rw [hk]; simp only [next,pushCall,Array.size_push]; omega
    · rw [ha]; simp only [next,pushCall,Array.size_push]; omega
    · rw [hb]; simp only [next,pushCall,Array.size_push]; omega
    · intro i hi
      rw [pk i (by simp [next,pushCall]; omega)]
      simp only [next,pushCall,Array.getElem?_push_lt hi,Array.getElem?_eq_getElem hi]
    · intro i hi
      rw [pa i (by simp [next,pushCall]; omega)]
      simp only [next,pushCall,Array.getElem?_push_lt hi,Array.getElem?_eq_getElem hi]
    · intro i hi
      rw [pb i (by simp [next,pushCall]; omega)]
      simp only [next,pushCall,Array.getElem?_push_lt hi,Array.getElem?_eq_getElem hi]
    · intro i hi
      cases i with
      | zero =>
        rw [pk _ (by simp [next,pushCall]),pa _ (by simp [next,pushCall]),pb _ (by simp [next,pushCall])]
        simp [next,pushCall]
      | succ i =>
        have row := added i (by omega)
        simp only [next,pushCall,Array.size_push] at row
        rw [show n+1-1-(i+1) = n-1-i by omega]
        simp only [Nat.add_assoc,Nat.add_comm 1 i] at row
        exact row

end Resumption.Vesper.Temporaries
