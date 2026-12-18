namespace Lookup.Vesper.InternerProof

/-- Dense symbol IDs are in order of first occurrence in the source history. -/
def Registered (t : Interner) (history : List String) : Prop :=
  Active t ∧ t.hashes.size = history.eraseDups.length ∧
    ∀ s : String, ∀ i, Named t s.toUTF8.data i ↔ history.eraseDups[i.toNat]? = some s

theorem initialized_empty {n : UInt64} {t : Interner}
    (start : Initializes n t) : Registered t [] := by
  obtain ⟨cap, ⟨⟨b, tail⟩, _⟩, e, bound, len⟩ := capacity_run n 16 4 rfl (by decide)
  obtain ⟨d, run⟩ := start.1
  have read : («initial_slot_capacity$fuel» (b+d+2) n : Option UInt64) = some cap :=
    tail (b+d) (by omega)
  have eq := run (b+d+3) (by omega)
  simp only [«interner_with_capacity$fuel», read, empty_slots_exact] at eq
  have same : blank cap = t := Option.some.inj eq
  subst t
  exact ⟨blank_active cap e bound len, rfl, fun _ _ => by simp [Named, blank]⟩

theorem registered_rank {t : Interner} {history : List String} (reg : Registered t history)
    (s : String) (i : UInt32) :
    Named t s.toUTF8.data i ↔ s ∈ history ∧ i.toNat = history.eraseDups.idxOf s := by
  have width := reg.1.width
  rw [reg.2.1] at width
  have ranked (h : s ∈ history) :
      Named t s.toUTF8.data (history.eraseDups.idxOf s).toUInt32 ∧
      (history.eraseDups.idxOf s).toUInt32.toNat = history.eraseDups.idxOf s := by
    have lt := List.idxOf_lt_length_iff.mpr (List.mem_eraseDups.mpr h)
    have nat : (history.eraseDups.idxOf s).toUInt32.toNat = history.eraseDups.idxOf s :=
      Nat.mod_eq_of_lt (by omega)
    rw [reg.2.2, nat]
    exact ⟨List.getElem?_eq_some_iff.mpr ⟨lt, List.getElem_idxOf lt⟩, rfl⟩
  constructor
  · intro named
    have present := List.mem_eraseDups.mp (List.mem_iff_getElem?.mpr
      ⟨_, (reg.2.2 s i).mp named⟩)
    obtain ⟨other, nat⟩ := ranked present
    exact ⟨present, (congrArg UInt32.toNat (reg.1.consistent.2.2.2 _ _ _ named other)).trans nat⟩
  · rintro ⟨present, rank⟩
    obtain ⟨other, nat⟩ := ranked present
    rw [UInt32.toNat_inj.mp (rank.trans nat.symm)]
    exact other

theorem registered_step {t u : Interner} {history : List String} {s : String} {id : UInt32}
    (reg : Registered t history)
    (count : t.hashes.size + 1 < 2^32) (query : s.toUTF8.data.size + 8 < 2^64)
    (width : t.text.toUTF8.data.size + s.toUTF8.data.size < 2^64)
    (run : Intern t s id u) :
    Registered u (history ++ [s]) ∧ id.toNat = (history ++ [s]).eraseDups.idxOf s := by
  obtain ⟨j, w, result, valid, present, size, _, _, step⟩ :=
    intern_exact t s reg.1 count query width
  let b := _root_.Vesper.ArenaCorrespondence.emptyBase
  let g : Growth := ⟨fun _ _ _ x => ((),x), fun _ _ _ _ x => ((),x)⟩
  have equal := settles_unique _ (run b g).1 (result b g).1
  have same : u = w := (Prod.mk.inj equal).2
  have ident : id = j := congrArg Symbol.id (Prod.mk.inj equal).1
  subst w j
  suffices h : Registered u (history ++ [s]) from
    ⟨h, ((registered_rank h s id).mp present).2⟩
  have order : (history ++ [s]).eraseDups =
      if s ∈ history then history.eraseDups else history.eraseDups ++ [s] := by
    rw [List.eraseDups_append]
    by_cases h : s ∈ history <;> simp [List.removeAll,h]
    rfl
  rcases step with ⟨rfl, old⟩ | ⟨rank, extend⟩
  · have hit := ((registered_rank reg _ _).mp old).1
    unfold Registered
    rw [order, ite_eq_left hit]
    exact reg
  · have absent : s ∉ history := by
      intro hit
      have prior := List.idxOf_lt_length_iff.mpr (List.mem_eraseDups.mpr hit)
      rw [← reg.2.1] at prior
      have cast : (history.eraseDups.idxOf s).toUInt32.toNat = history.eraseDups.idxOf s :=
        Nat.mod_eq_of_lt (by omega)
      have old := (registered_rank reg s _).mpr ⟨hit, cast⟩
      have same := valid.consistent.2.2.2 _ _ _ present ((extend _ _).mpr (Or.inl old))
      rw [← same] at cast
      omega
    unfold Registered
    rw [order, ite_eq_right absent]
    have limit := present.1
    refine ⟨valid, ?_, ?_⟩
    · rw [List.length_append, ← reg.2.1, List.length_singleton]
      omega
    intro q k
    rw [extend, reg.2.2]
    have utf : q.toUTF8.data = s.toUTF8.data ↔ q = s :=
      ⟨fun h => String.toByteArray_inj.mp (ByteArray.ext h), by rintro rfl; rfl⟩
    rw [utf, ← UInt32.toNat_inj, rank, reg.2.1]
    by_cases prior : k.toNat < history.eraseDups.length
    · rw [List.getElem?_append_left prior]
      simp [Nat.ne_of_lt prior]
    · have ge := Nat.le_of_not_gt prior
      rw [List.getElem?_append_right ge, List.getElem?_eq_none ge,
        List.getElem?_singleton]
      by_cases last : k.toNat = history.eraseDups.length
      · simp [last, eq_comm]
      · have ne : k.toNat - history.eraseDups.length ≠ 0 := by omega
        simp [last, ne]

theorem registered_history {t u : Interner} {names prior : List String}
    (reg : Registered t prior) (run : Added t names u) :
    Registered u (prior ++ names) := by
  induction run generalizing prior with
  | done => simpa using reg
  | step count query width run tail ih =>
    exact (by simpa using ih (registered_step reg count query width run).1)

end Lookup.Vesper.InternerProof
