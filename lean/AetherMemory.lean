import Std

/-!
Host numeric model for the Aether packages. This is not an extractor equivalence
proof, EPT/physical isolation theorem or proof of CAS/OS/cryptographic behavior.
No axiom asserting HKDF injectivity is valid for an arbitrary derivation.
-/
namespace Vesper.AetherMemory

def maxU64 : Nat := 18446744073709551615
def pageSize : Nat := 4096

/-- Exact checked half-open page interval. -/
def checkedInterval (start len : Nat) : Option (Nat × Nat) :=
  if 0 < len ∧ start % pageSize = 0 ∧ len % pageSize = 0 ∧ start + len ≤ maxU64
  then some (start, start + len) else none

theorem checked_interval_sound (start len lo hi : Nat)
    (h : checkedInterval start len = some (lo, hi)) :
    lo = start ∧ hi = start + len ∧ lo < hi ∧ hi ≤ maxU64 ∧
      lo % pageSize = 0 ∧ len % pageSize = 0 := by
  unfold checkedInterval at h
  split at h
  next guard =>
    simp only [Option.some.injEq, Prod.mk.injEq] at h
    rcases h with ⟨rfl, rfl⟩
    exact ⟨rfl, rfl, by omega, guard.2.2.2, guard.2.1, guard.2.2.1⟩
  next => contradiction

/-- Passing the endpoint guard makes UInt64's wrapped addition exact. -/
theorem checked_endpoint_exact (start len : UInt64)
    (guard : start.toNat + len.toNat ≤ maxU64) :
    (start + len).toNat = start.toNat + len.toNat := by
  rw [UInt64.toNat_add]
  apply Nat.mod_eq_of_lt
  simp only [maxU64] at guard
  omega

/-- Numeric separation concerns only the supplied address space. -/
theorem separated_no_common_address (aStart aEnd bStart bEnd p : Nat)
    (sep : aEnd ≤ bStart ∨ bEnd ≤ aStart)
    (inA : aStart ≤ p ∧ p < aEnd) :
    ¬ (bStart ≤ p ∧ p < bEnd) := by
  omega

/-- Adjacent half-open intervals do not overlap at their common endpoint. -/
theorem adjacent_endpoint_excluded (lo hi : Nat) :
    ¬ (lo ≤ hi ∧ hi < hi) := by omega

/-- A fault in an aligned interval has its entire enclosing page in that
interval. This proves more than merely accepting the fault's first byte. -/
theorem fault_page_contained (start len fault : Nat)
    (alignedStart : start % 4096 = 0) (alignedLen : len % 4096 = 0)
    (inside : start ≤ fault ∧ fault < start + len) :
    start ≤ fault - fault % 4096 ∧
      fault - fault % 4096 + 4096 ≤ start + len := by
  omega

/-- Complete metadata length len/4096 therefore covers every in-range fault. -/
theorem fault_page_index_bounded (len delta : Nat)
    (inside : delta < len) (alignedLen : len % 4096 = 0) :
    delta / 4096 < len / 4096 := by
  omega

/-- A bounded page slice cannot exceed the declared blob endpoint. -/
theorem page_slice_contained (offset blobLen p : Nat)
    (checkedEnd : offset + 4096 ≤ blobLen)
    (insidePage : offset ≤ p ∧ p < offset + 4096) :
    p < blobLen := by omega


/-! ## KVM slot plans

The slot verifier in `@vesper/aether-boot` sorts regions by start and compares each start with the
largest end seen so far. `running_reach_overlap` is the step it relies on: a
start below the reach of an earlier interval that does reach it overlaps that
interval. `slot_end_within_width` is the guest-address-width check. -/

theorem running_reach_overlap (aStart aEnd bStart bEnd : Nat)
    (sorted : aStart ≤ bStart) (below : bStart < aEnd) (nonempty : bStart < bEnd) :
    ¬ (aEnd ≤ bStart ∨ bEnd ≤ aStart) := by omega

theorem slot_end_within_width (gpa len bits p : Nat)
    (fits : gpa + len ≤ 2 ^ bits) (inside : gpa ≤ p ∧ p < gpa + len) :
    p < 2 ^ bits := by omega

/-! ## Snapshot-fork nonces (§37.3)

Model of the `Sealer` in `@vesper/aether-fork`: a nonce is `epoch * 2^32 + counter` (the
little-endian concatenation `epoch || counter`), with `counter < 2^32`. A
`ForkAuthority` hands out epochs `start, start+1, ...`. This proves nonce
uniqueness from distinct epochs alone. It assumes nothing about the derived
keys: no injectivity of BLAKE3, HKDF or any key derivation is used or assumed. -/

def counterSpace : Nat := 4294967296

def nonce (epoch counter : Nat) : Nat := epoch * counterSpace + counter

theorem nonce_injective (e₁ c₁ e₂ c₂ : Nat)
    (h₁ : c₁ < counterSpace) (h₂ : c₂ < counterSpace)
    (eq : nonce e₁ c₁ = nonce e₂ c₂) : e₁ = e₂ ∧ c₁ = c₂ := by
  unfold nonce counterSpace at *
  omega

theorem distinct_epochs_distinct_nonces (e₁ c₁ e₂ c₂ : Nat)
    (h₁ : c₁ < counterSpace) (h₂ : c₂ < counterSpace) (ne : e₁ ≠ e₂) :
    nonce e₁ c₁ ≠ nonce e₂ c₂ := by
  intro eq
  exact ne (nonce_injective e₁ c₁ e₂ c₂ h₁ h₂ eq).1

/-- Epochs issued by an authority starting at `start`: `start, ..., start+n-1`. -/
def issuedEpochs (start n : Nat) : List Nat := List.range' start n

theorem issued_epochs_nodup (start n : Nat) : (issuedEpochs start n).Nodup := by
  unfold issuedEpochs
  exact List.nodup_range' (s := start) (n := n)

/-- Clones `i ≠ j` of one authority never share a nonce, whatever counters
they reach (each below `2^32`). -/
theorem fork_clones_nonce_disjoint (start i j cᵢ cⱼ : Nat) (ne : i ≠ j)
    (hᵢ : cᵢ < counterSpace) (hⱼ : cⱼ < counterSpace) :
    nonce (start + i) cᵢ ≠ nonce (start + j) cⱼ :=
  distinct_epochs_distinct_nonces _ _ _ _ hᵢ hⱼ (by omega)

/-! ## Copy-on-write clone memory

A clone is the snapshot `base` plus a write overlay; writing one clone changes
only that page of that clone. -/

def cowWrite (mem : Nat → Nat) (page value : Nat) : Nat → Nat :=
  fun p => if p = page then value else mem p

theorem cow_write_reads_back (mem : Nat → Nat) (page value : Nat) :
    cowWrite mem page value page = value := by simp [cowWrite]

theorem cow_write_other_pages (mem : Nat → Nat) (page value q : Nat) (ne : q ≠ page) :
    cowWrite mem page value q = mem q := by simp [cowWrite, ne]

/-! ## Seccomp allowlist (wave seven)

The compiled VMM filter loads `nr` and runs a chain of `jeq k, ALLOW, next`
instructions, falling through to the default action. `scan` is that chain. -/

noncomputable def scan : List Nat → Nat → Bool
  | [], _ => false
  | k :: ks, nr => if nr = k then true else scan ks nr

theorem scan_allows_iff_mem (l : List Nat) (nr : Nat) : scan l nr = true ↔ nr ∈ l := by
  induction l with
  | nil => simp [scan]
  | cons k ks ih =>
    by_cases h : nr = k
    · simp [scan, h]
    · simp [scan, h, ih]

theorem scan_denies_unlisted (l : List Nat) (nr : Nat) (h : nr ∉ l) : scan l nr = false := by
  cases hs : scan l nr with
  | false => rfl
  | true => exact absurd ((scan_allows_iff_mem l nr).1 hs) h

/-! ## Hot-set prefetch batches

A contiguous run of `len` pages is issued as batches of at most `batch`
pages; `fuel` bounds the recursion (any `fuel ≥ len` suffices). -/

noncomputable def chunks (batch : Nat) : Nat → Nat → Nat → List (Nat × Nat)
  | 0, _, _ => []
  | fuel + 1, start, len =>
    if len = 0 then [] else (start, min batch len) :: chunks batch fuel (start + min batch len) (len - min batch len)

noncomputable def total : List (Nat × Nat) → Nat
  | [] => 0
  | p :: ps => p.2 + total ps

theorem chunks_bounded (batch fuel start len : Nat) :
    ∀ p ∈ chunks batch fuel start len, p.2 ≤ batch := by
  induction fuel generalizing start len with
  | zero => simp [chunks]
  | succ f ih =>
    intro p hp
    unfold chunks at hp
    split at hp
    · simp at hp
    · simp only [List.mem_cons] at hp
      rcases hp with rfl | hp
      · exact Nat.min_le_left _ _
      · exact ih _ _ p hp

theorem chunks_cover (batch fuel start len : Nat) (hb : 0 < batch) (hf : len ≤ fuel) :
    total (chunks batch fuel start len) = len := by
  induction fuel generalizing start len with
  | zero =>
    have : len = 0 := by omega
    subst this; simp [chunks, total]
  | succ f ih =>
    unfold chunks
    split
    · simp [total]; omega
    · simp only [total]
      have hm : 0 < min batch len := by
        simp [Nat.lt_min]; omega
      rw [ih (start + min batch len) (len - min batch len) (by omega)]
      have := Nat.min_le_right batch len
      omega

/-! ## Packed-ring cursors

Advancing a cursor by at most the ring size keeps its index in range and
flips the wrap counter exactly when the index passes the end. -/

def advance (size idx count : Nat) : Nat × Bool :=
  if idx + count ≥ size then (idx + count - size, true) else (idx + count, false)

theorem advance_in_range (size idx count : Nat) (hi : idx < size) (hc : count ≤ size) :
    (advance size idx count).1 < size := by
  unfold advance
  split <;> simp <;> omega

theorem advance_wraps_iff (size idx count : Nat) :
    (advance size idx count).2 = true ↔ idx + count ≥ size := by
  unfold advance
  split <;> simp_all

/-! ## Used-buffer notification suppression (EVENT_IDX)

`vring_need_event(event, new, old)` from virtio-v1.2 §2.7.10, on 16-bit
indices modelled as naturals below 2^16 with explicit modular subtraction:
it holds exactly when the driver's event index lies in the window
`[old, new)` of used indices the device has just published. -/

def sub16 (a b : Nat) : Nat := (a + 65536 - b) % 65536

def needEvent (event new old : Nat) : Bool :=
  decide (sub16 (sub16 new event) 1 < sub16 new old)

theorem needEvent_iff_window (event new old : Nat)
    (he : event < 65536) (hn : new < 65536) (ho : old < 65536) :
    needEvent event new old = true ↔ sub16 event old < sub16 new old := by
  unfold needEvent sub16
  simp only [decide_eq_true_eq]
  omega

theorem needEvent_empty_window (event idx : Nat) (he : event < 65536) (hi : idx < 65536) :
    needEvent event idx idx = false := by
  unfold needEvent sub16
  simp only [decide_eq_false_iff_not]
  omega

/-! ## IN_ORDER batches

The device closes a batch of in-order completions at the first buffer that
was not written to its full length, or at the last completion of the pass
(`true` = fully written). Every completion lands in exactly one batch, and
within a batch every buffer before the last (the ones the driver infers
without a used entry of their own) was fully written. -/

noncomputable def closeBatches : List Bool → List Bool → List (List Bool)
  | cur, [] => if cur.isEmpty then [] else [cur.reverse]
  | cur, b :: rest =>
      if b = false ∨ rest = [] then (b :: cur).reverse :: closeBatches [] rest
      else closeBatches (b :: cur) rest

theorem closeBatches_cover (cur xs : List Bool) :
    ((closeBatches cur xs).map List.length).sum = cur.length + xs.length := by
  induction xs generalizing cur with
  | nil => cases cur <;> simp [closeBatches]
  | cons b rest ih =>
    simp only [closeBatches]
    split
    · simp [ih]; omega
    · rw [ih]; simp; omega

theorem closeBatches_skipped_full (cur xs : List Bool) (hcur : ∀ b ∈ cur, b = true) :
    ∀ batch ∈ closeBatches cur xs, ∀ b ∈ batch.dropLast, b = true := by
  induction xs generalizing cur with
  | nil =>
    intro batch hb x hx
    cases cur with
    | nil => simp [closeBatches] at hb
    | cons c cs =>
      simp [closeBatches] at hb
      subst hb
      rw [List.dropLast_concat] at hx
      exact hcur x (List.mem_cons_of_mem c (List.mem_reverse.mp hx))
  | cons b rest ih =>
    intro batch hb x hx
    simp only [closeBatches] at hb
    split at hb
    · rcases List.mem_cons.mp hb with h | h
      · subst h
        rw [List.reverse_cons, List.dropLast_concat] at hx
        exact hcur x (List.mem_reverse.mp hx)
      · exact ih [] (by simp) batch h x hx
    · have hbt : b = true := by
        cases b <;> simp_all
      exact ih (b :: cur) (by
        intro y hy
        rcases List.mem_cons.mp hy with h | h
        · subst h; exact hbt
        · exact hcur y h) batch hb x hx

#print axioms checked_interval_sound
#print axioms checked_endpoint_exact
#print axioms separated_no_common_address
#print axioms adjacent_endpoint_excluded
#print axioms fault_page_contained
#print axioms fault_page_index_bounded
#print axioms page_slice_contained
#print axioms running_reach_overlap
#print axioms slot_end_within_width
#print axioms nonce_injective
#print axioms distinct_epochs_distinct_nonces
#print axioms issued_epochs_nodup
#print axioms fork_clones_nonce_disjoint
#print axioms cow_write_reads_back
#print axioms cow_write_other_pages
#print axioms scan_allows_iff_mem
#print axioms scan_denies_unlisted
#print axioms chunks_bounded
#print axioms chunks_cover
#print axioms advance_in_range
#print axioms advance_wraps_iff
#print axioms needEvent_iff_window
#print axioms needEvent_empty_window
#print axioms closeBatches_cover
#print axioms closeBatches_skipped_full
end Vesper.AetherMemory
