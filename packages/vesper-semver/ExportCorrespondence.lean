import ExportExtracted
import ReleaseContract

namespace Vesper.ExportCorrespondence
open ExportBlocks ReleaseContract

-- A slice length occupies one word. There are four calls before the
-- loop header and seven on the longest route back to the header.
abbrev sliceLimit : Nat := 2 ^ 64
abbrev entryCost : Nat := 4
abbrev scanCost : Nat := 7

abbrev Loop := UInt64 → UInt64 → Array UInt64 → Array UInt64 → UInt64 → Bool

def run (initial : Loop) : Nat → Loop
  | 0 => initial
  | k+1 => openO5 (run initial k)

theorem identity_exact (a b : String) :
    same_identity a b = true ↔ a ≠ "" ∧ a = b := by
  simp [same_identity, Id.run, pure]
  split <;> simp_all

theorem layout_exact (a b : Layout) :
    compatible_layout a b = true ↔
      a.size = b.size ∧ a.alignment ≠ 0 ∧ a.alignment = b.alignment ∧
      a.exact = b.exact ∧ b.bound ≤ a.bound ∧ (a.exact = true → b.bound = a.bound) := by
  simp [compatible_layout, Id.run, pure]
  (repeat' split) <;> grind

theorem read_at (a : Array UInt64) (i : UInt64) (h : i.toNat < a.size) :
    sw a i = a[i.toNat] := by
  simp [sw, «Option::unwrap_or», Id.run, pure, getElem?_pos a i.toNat h]

def step (i n : UInt64) (b a : Array UInt64) (size : UInt64) (again : α)
    (ret : Bool → α) : α :=
  if i < n then
    if size < sw a i then ret false
    else if sw a i = sw b i then again else ret false
  else ret true

theorem opened (f : Loop) (i n : UInt64) (b a : Array UInt64) (size : UInt64) :
    openO5 f i n b a size = step i n b a size (f (i+1) n b a size) id := by
  simp [step, openO5, Id.run, pure]
  (repeat' split) <;> grind

theorem fueled (k : Nat) (i n : UInt64) (b a : Array UInt64) (size : UInt64) :
    «$block_compatible_offsets_5$fuel» (m := Option) (k + scanCost) i n b a size =
      step i n b a size («$block_compatible_offsets_5$fuel» (m := Option) k (i+1) n b a size) some := by
  simp only [step, «$block_compatible_offsets_5$fuel», «$block_compatible_offsets_6$fuel», «$block_compatible_offsets_7$fuel», «$block_compatible_offsets_8$fuel», «$block_compatible_offsets_9$fuel», «$block_compatible_offsets_10$fuel», «$block_compatible_offsets_11$fuel», «$block_compatible_offsets_12$fuel», «$block_compatible_offsets_13$fuel», «$block_compatible_offsets_15$fuel»]
  simp [pure]

def Matches (a b : Array UInt64) (size : UInt64) (i : Nat) : Prop :=
  ∀ j, i ≤ j → ∀ h : j < a.size, a[j] ≤ size ∧ a[j]? = b[j]?

theorem scan (start : Loop) (a b : Array UInt64) (size n : UInt64)
    (ha : n.toNat = a.size) (hb : n.toNat = b.size) (extra fuel : Nat)
    (left : Nat) (i : UInt64) (count : i.toNat + left = n.toNat) :
    let result := run start (left + 1 + extra) i n b a size
    «$block_compatible_offsets_5$fuel» (m := Option) (scanCost * (left + 1) + fuel) i n b a size =
      some result ∧ (result = true ↔ Matches a b size i.toNat) := by
  induction left generalizing i with
  | zero =>
    have stop : ¬ i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    simp [run, Nat.add_comm 1 extra, Nat.add_comm scanCost fuel, Nat.mul_one, fueled, opened, step, stop, Matches]
    omega
  | succ l ih =>
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have next : (i + 1).toNat = i.toNat + 1 := by
      have := n.toNat_lt
      rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
    have h := ih (i+1) (by omega)
    have here : Matches a b size i.toNat ↔
        sw a i ≤ size ∧ sw a i = sw b i ∧ Matches a b size (i+1).toNat := by
      have ia : i.toNat < a.size := by omega
      have ib : i.toNat < b.size := by omega
      rw [read_at a i ia, read_at b i ib]
      constructor
      · intro ok
        obtain ⟨le, eq⟩ := ok i.toNat (by omega) ia
        exact ⟨le, by simpa [ia, ib] using eq, fun j hj => ok j (by omega)⟩
      · rintro ⟨le, eq, rest⟩ j hj hj'
        by_cases e : i.toNat = j
        · subst j
          exact ⟨le, by simp [ia, ib, eq]⟩
        · exact rest j (by omega) hj'
    rw [show scanCost * (l.succ + 1) + fuel = scanCost * (l + 1) + fuel + scanCost by unfold scanCost; omega,
        show l.succ + 1 + extra = l + 1 + extra + 1 by omega]
    simp only [run, opened, fueled, step, more, ↓reduceIte, here]
    split <;> try split
    all_goals grind

theorem matches_all (a b : Array UInt64) (size : UInt64) (len : a.size = b.size) :
    Matches a b size 0 ↔ a = b ∧ ∀ j, ∀ h : j < a.size, a[j] ≤ size := by
  constructor
  · intro ok
    refine ⟨Array.ext len ?_, fun j h => (ok j (Nat.zero_le j) h).1⟩
    intro i ha hb
    simpa [ha, hb] using (ok i (Nat.zero_le i) ha).2
  · rintro ⟨rfl, fits⟩ j _ h
    exact ⟨fits j h, rfl⟩

theorem offsets (start : Loop) (a b : Array UInt64) (size : UInt64)
    (ha : a.size < sliceLimit) (hb : b.size < sliceLimit) (extra fuel : Nat) :
    let result := openO (run start (a.size + 1 + extra)) a b size
    «compatible_offsets$fuel» (m := Option) (scanCost * (a.size + 1) + fuel + entryCost) a b size =
      some result ∧ (result = true ↔ a = b ∧ ∀ j, ∀ h : j < a.size, a[j] ≤ size) := by
  have la : a.size.toUInt64.toNat = a.size := by simp [Nat.mod_eq_of_lt ha]
  have lb : b.size.toUInt64.toNat = b.size := by simp [Nat.mod_eq_of_lt hb]
  simp only [openO, Id.run, pure, «compatible_offsets$fuel», «$block_compatible_offsets_0$fuel»,
    «$block_compatible_offsets_1$fuel», «$block_compatible_offsets_2$fuel», «$block_compatible_offsets_3$fuel»]
  by_cases len : a.size = b.size
  · have h := scan start a b size a.size.toUInt64 la (la.trans len) extra fuel a.size 0 (by simp [la])
    rw [UInt64.toNat_zero, matches_all a b size len] at h
    simpa [← len] using h
  · have ne : a.size.toUInt64 ≠ b.size.toUInt64 := fun eq => len (la.symm.trans ((congrArg UInt64.toNat eq).trans lb))
    have different : a ≠ b := fun eq => len (congrArg Array.size eq)
    simp [ne, different]

def offsetWords (a : Array UInt64) : List Nat := a.toList.map UInt64.toNat

def describe (s f m : String) (l : Layout) (a : Array UInt64) : Export :=
  ⟨⟨s, f, m, l.size.toNat, l.alignment.toNat, offsetWords a, l.exact⟩, l.bound.toNat⟩

def Complete (s f m : String) (l : Layout) (a : Array UInt64) : Prop :=
  s ≠ "" ∧ f ≠ "" ∧ m ≠ "" ∧ l.alignment ≠ 0 ∧ ∀ j, ∀ h : j < a.size, a[j] ≤ l.size

theorem offsets_injective (a b : Array UInt64) :
    offsetWords a = offsetWords b ↔ a = b := by
  constructor
  · intro eq
    have h := congrArg (List.map Nat.toUInt64) eq
    simpa [offsetWords, List.map_map, Function.comp_def] using h
  · rintro rfl
    rfl

theorem comparison (start : Loop) (s t f g m n : String) (x y : Layout)
    (a b : Array UInt64) (ha : a.size < sliceLimit) (hb : b.size < sliceLimit) (extra fuel : Nat) :
    let result := openE (openO (run start (a.size + 1 + extra))) s t f g m n x y a b
    «export_compatible$fuel» (m := Option) (scanCost * (a.size + 1) + fuel + (entryCost + 1)) s t f g m n x y a b =
      some result ∧ (result = true ↔ Complete s f m x a ∧ Compatible (describe s f m x a) (describe t g n y b)) := by
  have h := offsets start a b x.size ha hb extra fuel
  dsimp only at h
  simp only [openE, Id.run, pure, «export_compatible$fuel», h.1]
  simp [bind, Option.bind]
  (repeat' split) <;> simp [h.2, Complete, Compatible,
    describe, offsets_injective, ← UInt64.le_iff_toNat_le] <;> simp only [identity_exact, layout_exact] at * <;> grind

theorem checked_client (start : Loop) (s t f g m n : String) (x y : Layout)
    (a b : Array UInt64) (ha : a.size < sliceLimit) (hb : b.size < sliceLimit) (extra fuel : Nat)
    (accepted : «export_compatible$fuel» (m := Option) (scanCost * (a.size + 1) + fuel + (entryCost + 1))
      s t f g m n x y a b = some true)
    (client : Identity → Nat → Prop)
    (proof : ∀ cost, Permitted (describe s f m x a) cost → client (describe s f m x a).key cost)
    (cost : Nat) (h : Permitted (describe t g n y b) cost) :
    openE (openO (run start (a.size + 1 + extra))) s t f g m n x y a b = true ∧
      client (describe t g n y b).key cost := by
  have agreement := comparison start s t f g m n x y a b ha hb extra fuel
  have ok := Option.some.inj (agreement.1.symm.trans accepted)
  exact ⟨ok, client_transport (agreement.2.mp ok).2 client proof cost h⟩

end Vesper.ExportCorrespondence
