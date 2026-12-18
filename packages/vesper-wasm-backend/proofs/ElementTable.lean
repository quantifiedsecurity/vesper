namespace Vesper.ElementCorrespondence
open ArenaCorrespondence TableEquations

abbrev Entries := Array UInt64
abbrev WriteResult := Unit × Entries

inductive WritePoint where
  | entry (t : Entries) (key : UInt32) (v : UInt64)
  | init (key : UInt32) (t : Entries) (v : UInt64)
  | test (i : UInt64) (t : Entries) (v : UInt64)
  | exit (i : UInt64) (t : Entries) (v : UInt64)
  | done (i : UInt64) (t : Entries) (v : UInt64)
  | more (i : UInt64) (t : Entries) (v : UInt64)
  | push (i : UInt64) (t : Entries) (v : UInt64)

def writeBlock (s : WritePoint) (k : WritePoint → WriteResult) : WriteResult :=
  match s with
  | .entry t i v => open_set64 (fun a b c => k (.init a b c)) t i v
  | .init i t v => «open_$block_set64_0» (fun a b c => k (.test a b c)) i t v
  | .test i t v => «open_$block_set64_1» (fun a b c => k (.exit a b c))
      (fun a b c => k (.more a b c)) i t v
  | .exit i t v => «open_$block_set64_3» (fun a b c => k (.done a b c)) i t v
  | .done i t v => «open_$block_set64_2» i t v
  | .more i t v => «open_$block_set64_4» (fun a b c => k (.push a b c)) i t v
  | .push i t v => «open_$block_set64_5» (fun a b c => k (.test a b c)) i t v

noncomputable def writeFuel (n : Nat) (s : WritePoint) : Option WriteResult :=
  match s with
  | .entry t i v => «set64$fuel» n t i v
  | .init i t v => «$block_set64_0$fuel» n i t v
  | .test i t v => «$block_set64_1$fuel» n i t v
  | .exit i t v => «$block_set64_3$fuel» n i t v
  | .done i t v => «$block_set64_2$fuel» n i t v
  | .more i t v => «$block_set64_4$fuel» n i t v
  | .push i t v => «$block_set64_5$fuel» n i t v

theorem write_step_fuel : FuelStep writeBlock writeFuel := by
  intro n s
  cases s with
  | entry t i v => exact .inr ⟨.init i t v, fun _ => rfl, rfl⟩
  | init i t v => exact .inr ⟨.test (UInt64.ofInt i.toNat) t v, fun _ => rfl, rfl⟩
  | test i t v =>
    by_cases h : t.size.toUInt64 > i
    · refine Or.inr ⟨.exit i t v, ?_, ?_⟩
      · simp [writeBlock, «open_$block_set64_1», h, Id.run, pure]
      · simp [writeFuel, «$block_set64_1$fuel», h]
    · refine Or.inr ⟨.more i t v, ?_, ?_⟩
      · simp [writeBlock, «open_$block_set64_1», h, Id.run, pure]
      · simp [writeFuel, «$block_set64_1$fuel», h]
  | exit i t v => exact .inr ⟨.done i t v, fun _ => rfl, rfl⟩
  | done i t v => exact .inl ⟨((), t.setIfInBounds i.toNat v), fun _ => rfl, rfl⟩
  | more i t v => exact .inr ⟨.push i t v, fun _ => rfl, rfl⟩
  | push i t v => exact .inr ⟨.test i (t.push 0) v, fun _ => rfl, rfl⟩

private theorem write_alt (v : WriteResult) : ∃ w, v ≠ w := by
  refine ⟨((), v.2.push 0), fun h => ?_⟩
  have := congrArg (fun x : WriteResult => x.2.size) h
  simp at this

theorem write_run_iff (n : Nat) (s : WritePoint) (v : WriteResult) :
    writeFuel n s = some v ↔ ∃ cost, cost ≤ n ∧ BlockRun writeBlock s cost v := by
  refine block_run_iff write_alt ?_ write_step_fuel n s v
  intro s
  cases s <;> rfl

private theorem write_loop (t : Entries) (i v : UInt64) (extra : Nat)
    (fits : t.size < UInt64.size) (small : i.toNat < UInt32.size)
    (padding : i.toNat + 1 - t.size = extra) :
    BlockRun writeBlock (.test i t v) (3 * extra + 3)
      ((), (t ++ Array.replicate extra 0).setIfInBounds i.toNat v) := by
  induction extra generalizing t with
  | zero =>
    have done : t.size.toUInt64 > i := by
      simp [GT.gt, UInt64.lt_iff_toNat_lt, Nat.mod_eq_of_lt fits]
      omega
    simp only [Array.replicate_zero, Array.append_empty]
    refine BlockRun.jump (t := .exit i t v) ?_
      (.jump (t := .done i t v) (fun _ => rfl) (.done (fun _ => rfl)))
    simp [writeBlock, «open_$block_set64_1», done, Id.run, pure]
  | succ extra ih =>
    have more : ¬ t.size.toUInt64 > i := by
      simp [GT.gt, UInt64.lt_iff_toNat_lt, Nat.mod_eq_of_lt fits]
      omega
    unfold UInt32.size at small
    have tail := ih (t.push 0) (by rw [Array.size_push]; unfold UInt64.size; omega) (by simp; omega)
    rw [Array.replicate_succ', ← Array.append_assoc, ← Array.push_eq_append,
        Nat.mul_succ, Nat.add_assoc]
    refine BlockRun.jump (t := .more i t v) ?_
      (.jump (t := .push i t v) (fun _ => rfl)
        (.jump (t := .test i (t.push 0) v) (fun _ => rfl) tail))
    simp [writeBlock, «open_$block_set64_1», more, Id.run, pure]

def padded (t : Entries) (key : UInt32) :=
  t ++ Array.replicate (key.toNat + 1 - t.size) 0

def updated (t : Entries) (key : UInt32) (v : UInt64) :=
  (padded t key).setIfInBounds key.toNat v

/-- Two entry blocks, then three blocks per push and three for the final write. -/
def writeCost (t : Entries) (key : UInt32) := 3 * (key.toNat + 1 - t.size) + 5

theorem write_terminates (t : Entries) (key : UInt32) (v : UInt64)
    (fits : t.size < UInt64.size) :
    BlockRun writeBlock (.entry t key v) (writeCost t key) ((), updated t key v) := by
  let i := UInt64.ofInt key.toNat
  have eq : i.toNat = key.toNat := by
    have := key.toNat_lt
    simp [i, UInt64.ofInt]
    omega
  have tail := write_loop t i v (key.toNat + 1 - t.size) fits
    (by rw [eq]; exact key.toNat_lt) (by rw [eq])
  rw [eq] at tail
  exact .jump (t := .init key t v) (fun _ => rfl)
    (.jump (t := .test i t v) (fun _ => rfl) tail)

theorem write_exact (t : Entries) (key : UInt32) (v : UInt64) (n : Nat) (result : WriteResult)
    (fits : t.size < UInt64.size) :
    «set64$fuel» n t key v = some result ↔
      writeCost t key ≤ n ∧ result = ((), updated t key v) := by
  have ok := write_terminates t key v fits
  rw [← show writeFuel n (.entry t key v) = («set64$fuel» n t key v : Option WriteResult) from rfl,
    write_run_iff]
  constructor
  · rintro ⟨c, le, run⟩
    obtain ⟨rfl, eq⟩ := block_run_unique write_alt run ok
    exact ⟨le, eq⟩
  · rintro ⟨le, rfl⟩
    exact ⟨_, le, ok⟩

theorem updated_size (t : Entries) (key : UInt32) (v : UInt64) :
    (updated t key v).size = max t.size (key.toNat + 1) := by
  simp [updated, padded]
  omega

theorem updated_slot (t : Entries) (key : UInt32) (v : UInt64) :
    (updated t key v)[key.toNat]? = some v := by
  apply Array.getElem?_setIfInBounds_self_of_lt
  simp [padded]
  omega

theorem updated_frame (t : Entries) (key : UInt32) (v : UInt64) (s : UInt64)
    (other : key.toNat ≠ s.toNat) :
    bound_element (updated t key v) s = bound_element t s := by
  rw [binding_lookup, binding_lookup, updated, Array.getElem?_setIfInBounds_ne other]
  by_cases live : s.toNat < t.size
  · rw [padded, Array.getElem?_append_left live]
  · have absent := Nat.le_of_not_gt live
    rw [padded, Array.getElem?_append_right absent, Array.getElem?_replicate,
      Array.getElem?_eq_none absent]
    by_cases h : s.toNat - t.size < key.toNat + 1 - t.size <;> simp [h]

theorem write_clears {t u : Entries} {key : UInt32} {n : Nat}
    (fits : t.size < UInt64.size)
    (ok : «set64$fuel» n t key 0 = some ((), u)) :
    bound_element u key.toUInt64 = none := by
  have eq := ((write_exact t key 0 n ((), u) fits).mp ok).2
  cases eq
  simp [binding_lookup, updated_slot]

theorem write_preserves {t u : Entries} {key : UInt32} {v s : UInt64} {n : Nat}
    (fits : t.size < UInt64.size)
    (ok : «set64$fuel» n t key v = some ((), u))
    (other : key.toNat ≠ s.toNat) :
    bound_element u s = bound_element t s := by
  cases ((write_exact t key v n ((), u) fits).mp ok).2
  exact updated_frame t key v s other

theorem write_installs {t u : Entries} {key : UInt32} {v : UInt64} {n : Nat}
    (fits : t.size < UInt64.size)
    (ok : «set64$fuel» n t key v = some ((), u)) :
    u[key.toNat]? = some v := by
  cases ((write_exact t key v n ((), u) fits).mp ok).2
  exact updated_slot t key v

open ViewCorrespondence ScopedMemory

theorem written_access {t u : Entries} {key address : UInt32} {byte wide : Bool} {n : Nat}
    {locals : UInt32 → UInt64} {ptr index : UInt64}
    (fits : t.size < UInt64.size)
    (ok : «set64$fuel» n t key (encode_element address (element_stride byte)) = some ((), u))
    (saved : emittedAddress wide byte ptr index = some (locals address).toNat)
    (write : Bool) (value : UInt64) (lane : Nat) :
    bindingRequest u key.toUInt64 locals wide write value lane =
      request wide byte ptr index write value lane := by
  apply binding_access _ saved
  simpa using write_installs fits ok

theorem read_installed {t u : Entries} {key : UInt32} {v : UInt64} {n : Nat}
    (fits : t.size < UInt64.size)
    (ok : «set64$fuel» n t key v = some ((), u)) :
    key.toUInt64 < u.size.toUInt64 ∧ u64_at u key.toUInt64 = v := by
  have live := write_installs fits ok
  constructor
  · cases ((write_exact t key v n ((), u) fits).mp ok).2
    have := key.toNat_lt
    rw [updated_size, UInt64.lt_iff_toNat_lt]
    simp
    unfold UInt64.size at fits
    omega
  · simp [u64_at, live, Id.run, pure]

/-- For the Some(binding) branch, first record the address on the value,
then copy its nonzero entry to the resolved name slot. Both tables can
start empty or be sparse. -/
theorem transferred_access {values recorded names bound : Entries}
    {id slot address : UInt32} {byte wide : Bool} {n m : Nat}
    {locals : UInt32 → UInt64} {ptr index : UInt64}
    (fits : values.size < UInt64.size) (slots : names.size < UInt64.size)
    (record : «set64$fuel» n values id (encode_element address (element_stride byte)) =
      some ((), recorded))
    (install : «set64$fuel» m names slot (u64_at recorded id.toUInt64) = some ((), bound))
    (saved : emittedAddress wide byte ptr index = some (locals address).toNat)
    (write : Bool) (value : UInt64) (lane : Nat) :
    id.toUInt64 < recorded.size.toUInt64 ∧ u64_at recorded id.toUInt64 ≠ 0 ∧
    bindingRequest bound slot.toUInt64 locals wide write value lane =
      request wide byte ptr index write value lane := by
  obtain ⟨live, exactEntry⟩ := read_installed fits record
  rw [exactEntry] at install ⊢
  exact ⟨live, (binding_roundtrip address byte).1,
    written_access slots install saved write value lane⟩

end Vesper.ElementCorrespondence
