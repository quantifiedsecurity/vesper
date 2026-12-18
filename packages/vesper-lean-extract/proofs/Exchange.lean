import ExchangeExtracted

namespace Vesper.Exchange
open ExchangeBlocks

abbrev Words := Array UInt64

def exchanged : Nat → Words → Words → Columns
  | 0, a, b => ⟨a, b⟩
  | n + 1, a, b => exchanged n b a

def fields : Nat → UInt64 → UInt64 → Columns → Unit × Columns
  | 0 => fun _ _ _ => default
  | f + 1 => openF1 (fields f)

def roots : Nat → UInt64 → UInt64 → Words → Words → Unit × Words × Words
  | 0 => fun _ _ _ _ => default
  | f + 1 => openR1 (roots f)

abbrev exitCost : Nat := 2
abbrev roundCost : Nat := 3
abbrev entryCost : Nat := 2

def roundsFuel : Nat → Nat
  | 0 => exitCost
  | n + 1 => roundsFuel n + roundCost

theorem steps (a b : Words) (i bound : UInt64) (n : Nat)
    (fit : i.toNat + n = bound.toNat) (extra : Nat) :
    let out := exchanged n a b
    fields (extra + n + 1) i bound ⟨a, b⟩ = ((), out) ∧
    roots (extra + n + 1) i bound a b = ((), out.left, out.right) ∧
    «$block_exchange_fields_1$fuel» (extra + roundsFuel n) i bound ⟨a, b⟩ = some ((), out) ∧
    «$block_exchange_roots_1$fuel» (extra + roundsFuel n) i bound a b = some ((), out.left, out.right) := by
  induction n generalizing i a b with
  | zero =>
    have eq := UInt64.toNat_inj.mp fit
    subst i
    rw [fields, roots, roundsFuel]
    simp only [openF1, openR1, «$block_exchange_fields_1$fuel», «$block_exchange_fields_3$fuel»,
      «$block_exchange_roots_1$fuel», «$block_exchange_roots_3$fuel»,
      decide_eq_false (UInt64.lt_irrefl bound)]
    exact ⟨rfl, rfl, rfl, rfl⟩
  | succ n ih =>
    have lt : i < bound := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have step : (i + 1).toNat = i.toNat + 1 := by
      rw [UInt64.toNat_add]
      have le : i.toNat + 1 ≤ bound.toNat := by omega
      exact Nat.mod_eq_of_lt (Nat.lt_of_le_of_lt le (UInt64.toNat_lt bound))
    rw [fields, roots, roundsFuel, ← Nat.add_assoc extra (roundsFuel n)]
    simp only [openF1, openR1, «$block_exchange_fields_1$fuel», «$block_exchange_fields_2$fuel»,
      «$block_exchange_fields_4$fuel», «$block_exchange_roots_1$fuel»,
      «$block_exchange_roots_2$fuel», «$block_exchange_roots_4$fuel», decide_eq_true lt]
    exact ih b a (i + 1) (by rw [step]; omega)

theorem exchange (a b : Words) (bound : UInt64) (extra : Nat) :
    let out := exchanged bound.toNat a b
    let depth := extra + bound.toNat + 1
    let fuel := extra + roundsFuel bound.toNat + entryCost
    openF (fields depth) ⟨a, b⟩ bound = ((), out) ∧
    openR (roots depth) a b bound = ((), out.left, out.right) ∧
    «exchange_fields$fuel» fuel ⟨a, b⟩ bound = some ((), out) ∧
    «exchange_roots$fuel» fuel a b bound = some ((), out.left, out.right) := by
  simp only [«exchange_fields$fuel», «$block_exchange_fields_0$fuel»,
    «exchange_roots$fuel», «$block_exchange_roots_0$fuel»]
  exact steps a b 0 bound bound.toNat (by simp) extra

theorem insufficient (a b : Words) (bound : UInt64) :
    «exchange_fields$fuel» entryCost ⟨a, b⟩ bound = Option.none ∧
    «exchange_roots$fuel» entryCost a b bound = Option.none := by
  simp only [«exchange_fields$fuel», «$block_exchange_fields_0$fuel», «$block_exchange_fields_1$fuel»,
    «exchange_roots$fuel», «$block_exchange_roots_0$fuel», «$block_exchange_roots_1$fuel»]
  exact ⟨rfl, rfl⟩

end Vesper.Exchange
