namespace Vesper.ModalCorrespondence.NameIndex
noncomputable section

/- `index_names` appends one table per kind of name to the graph, and the lookups
read a table where they once scanned the declarations. The nominal table holds,
for every name, the row the scan finds. -/

abbrev noRow : UInt64 := 18446744073709551615

def nameWord (name : UInt32) : UInt64 := UInt64.ofInt (Int.ofNat name.toNat)

/-- Write `value` at `name`'s slot of a table unless an earlier row claimed it. -/
def claim (g : Array UInt64) (table names name value : UInt64) : Array UInt64 :=
  if name < names ∧ u64_at g (table+name) = noRow then g.setIfInBounds (table+name).toNat value else g

/-- Only the slots of one table may differ. -/
structure Outside (table names : UInt64) (g h : Array UInt64) : Prop where
  size : h.size = g.size
  same : ∀ k : Nat, k < table.toNat ∨ table.toNat + names.toNat ≤ k → h[k]? = g[k]?

theorem Outside.refl (table names : UInt64) (g : Array UInt64) : Outside table names g g :=
  ⟨rfl, fun _ _ => rfl⟩

theorem Outside.trans {table names : UInt64} {a b c : Array UInt64}
    (x : Outside table names a b) (y : Outside table names b c) : Outside table names a c :=
  ⟨y.size.trans x.size, fun k out => (y.same k out).trans (x.same k out)⟩

theorem claim_outside (g : Array UInt64) (table names name value : UInt64)
    (fits : table.toNat + names.toNat < 2^64) : Outside table names g (claim g table names name value) := by
  unfold claim
  split
  next hit =>
    have small := UInt64.lt_iff_toNat_lt.mp hit.1
    have slot : (table+name).toNat = table.toNat + name.toNat := by
      rw [UInt64.toNat_add, Nat.mod_eq_of_lt (by omega)]
    refine ⟨Array.size_setIfInBounds .., fun k out => ?_⟩
    rw [Array.getElem?_setIfInBounds_ne (by omega)]
  · exact .refl ..

theorem note_claim (g : Array UInt64) (table names name : UInt64) (owner : UInt32) :
    note_constructor g table names name owner = ((), claim g table names name (nameWord owner)) := by
  unfold claim nameWord
  by_cases small : name < names <;> by_cases free : u64_at g (table+name) = noRow <;>
    simp [note_constructor, Id.run, pure, small, free]
  all_goals simp_all


variable (adts : Array AdtNode) (aliases : Array TypeAliasNode) (declared function_names : Array UInt32)
  (graph : Array UInt64) (lists : Array ListRef) (pool spelled_names : Array UInt32)
  (variants : Array VariantNode) (missing : UInt32) (names : UInt64)

def constructorWrites (adt : AdtNode) (table j : UInt64) (g : Array UInt64) : Array UInt64 :=
  let id := list_at lists pool missing adt.variants j
  claim (claim g table names (nameWord (variant_node variants missing id).name) (nameWord adt.name))
    table names (nameWord (word_or spelled_names (nameWord id) missing)) (nameWord adt.name)

theorem constructorWrites_outside (adt : AdtNode) (table j : UInt64) (g : Array UInt64)
    (fits : table.toNat + names.toNat < 2^64) :
    Outside table names g (constructorWrites lists pool spelled_names variants missing names adt table j g) :=
  (claim_outside _ _ _ _ _ fits).trans (claim_outside _ _ _ _ _ fits)

theorem step_up (i bound : UInt64) (less : i < bound) : (i+1).toNat = i.toNat+1 := by
  have h := UInt64.lt_iff_toNat_lt.mp less
  rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by have := bound.toNat_lt; omega)]

theorem variant_loop (i bound table : UInt64) (adt : AdtNode) (jbound : UInt64)
    (fits : table.toNat + names.toNat < 2^64) (k : Nat) :
    ∀ (j : UInt64) (g : Array UInt64), jbound.toNat - j.toNat = k →
    ∃ out, Outside table names g out ∧ ∀ fuel,
      «$block_index_names_37$fuel» (m := Option) (fuel + (3*k+3)) i bound j jbound adt table adts g
        lists missing names pool spelled_names variants =
      «$block_index_names_34$fuel» (m := Option) fuel (i+1) bound table adts out
        lists missing names pool spelled_names variants := by
  induction k with
  | zero =>
    intro j g rem
    have done : ¬ j < jbound := by rw [UInt64.lt_iff_toNat_lt]; omega
    refine ⟨g, .refl .., fun fuel => ?_⟩
    simp only [Nat.mul_zero, Nat.zero_add, «$block_index_names_37$fuel», «$block_index_names_39$fuel»,
      «$block_index_names_41$fuel», decide_eq_false done, Bool.false_eq_true, ↓reduceIte]
  | succ k ih =>
    intro j g rem
    have more : j < jbound := by rw [UInt64.lt_iff_toNat_lt]; omega
    have next := step_up j jbound more
    obtain ⟨out, outside, run⟩ := ih (j+1)
      (constructorWrites lists pool spelled_names variants missing names adt table j g) (by omega)
    refine ⟨out, (constructorWrites_outside _ _ _ _ _ _ _ _ _ _ fits).trans outside, fun fuel => ?_⟩
    have cost : fuel + (3*(k+1)+3) = (fuel + (3*k+3)) + 3 := by omega
    rw [cost, ← run]
    simp only [«$block_index_names_37$fuel», «$block_index_names_38$fuel», «$block_index_names_40$fuel»,
      decide_eq_true more, ↓reduceIte, note_claim]
    rfl


theorem adt_loop (table bound : UInt64) (fits : table.toNat + names.toNat < 2^64) (k : Nat) :
    ∀ (i : UInt64) (g : Array UInt64), bound.toNat - i.toNat = k →
    ∃ out cost, Outside table names g out ∧ ∀ fuel,
      «$block_index_names_34$fuel» (m := Option) (fuel + cost) i bound table adts g
        lists missing names pool spelled_names variants = some ((), out) := by
  induction k with
  | zero =>
    intro i g rem
    have done : ¬ i < bound := by rw [UInt64.lt_iff_toNat_lt]; omega
    refine ⟨g, 2, .refl .., fun fuel => ?_⟩
    simp only [«$block_index_names_34$fuel», «$block_index_names_36$fuel», decide_eq_false done,
      Bool.false_eq_true, ↓reduceIte]
    rfl
  | succ k ih =>
    intro i g rem
    have more : i < bound := by rw [UInt64.lt_iff_toNat_lt]; omega
    have next := step_up i bound more
    let adt := adt_node adts missing i
    obtain ⟨mid, inside, inner⟩ := variant_loop adts lists pool spelled_names variants missing names
      i bound table adt (list_len lists adt.variants) fits _ 0 g rfl
    obtain ⟨out, cost, outside, run⟩ := ih (i+1) mid (by omega)
    refine ⟨out, (cost + (3*((list_len lists adt.variants).toNat - (0 : UInt64).toNat)+3)) + 2,
      inside.trans outside, fun fuel => ?_⟩
    have split : fuel + ((cost + (3*((list_len lists adt.variants).toNat - (0 : UInt64).toNat)+3)) + 2) =
        ((fuel + cost) + (3*((list_len lists adt.variants).toNat - (0 : UInt64).toNat)+3)) + 2 := by omega
    rw [split, ← run fuel, ← inner (fuel + cost)]
    simp only [«$block_index_names_34$fuel», «$block_index_names_35$fuel», decide_eq_true more, ↓reduceIte]
    rfl

def adtRows (table : UInt64) : Nat → UInt64 → Array UInt64 → Array UInt64
  | 0, _, g => g
  | k+1, i, g => adtRows table k (i+1) (claim g table names (nameWord (adt_node adts missing i).name) i)

def aliasRows (table : UInt64) : Nat → UInt64 → Array UInt64 → Array UInt64
  | 0, _, g => g
  | k+1, i, g => aliasRows table k (i+1)
      (claim g table names (nameWord (alias_name_at aliases missing i)) (adts.size.toUInt64 + i))

theorem alias_loop (nominals constructors bound : UInt64) (k : Nat) :
    ∀ (i : UInt64) (g : Array UInt64), bound.toNat - i.toNat = k → ∀ fuel,
      «$block_index_names_24$fuel» (m := Option) (fuel + (7*k+2)) i bound nominals constructors adts aliases g
        lists missing names pool spelled_names variants =
      «$block_index_names_34$fuel» (m := Option) fuel 0 adts.size.toUInt64 constructors adts
        (aliasRows adts aliases missing names nominals k i g) lists missing names pool spelled_names variants := by
  induction k with
  | zero =>
    intro i g rem fuel
    have done : ¬ i < bound := by rw [UInt64.lt_iff_toNat_lt]; omega
    simp only [«$block_index_names_24$fuel», «$block_index_names_26$fuel», decide_eq_false done,
      Bool.false_eq_true, ↓reduceIte, aliasRows]
  | succ k ih =>
    intro i g rem fuel
    have more : i < bound := by rw [UInt64.lt_iff_toNat_lt]; omega
    have next := step_up i bound more
    rw [aliasRows, ← ih (i+1) _ (by omega) fuel]
    have cost : fuel + (7*(k+1)+2) = (fuel + (7*k+2)) + 7 := by omega
    have step : ∀ rest,
        «$block_index_names_24$fuel» (m := Option) (rest + 7) i bound nominals constructors adts aliases g
          lists missing names pool spelled_names variants =
        «$block_index_names_24$fuel» (m := Option) rest (i+1) bound nominals constructors adts aliases
          (claim g nominals names (nameWord (alias_name_at aliases missing i)) (adts.size.toUInt64 + i)) lists missing names pool spelled_names variants := by
      intro rest
      by_cases small : nameWord (alias_name_at aliases missing i) < names <;>
        by_cases free : u64_at g (nominals + nameWord (alias_name_at aliases missing i)) = noRow <;>
        (simp only [nameWord, noRow, Int.ofNat_eq_coe] at small free
         simp [claim, nameWord, noRow, Int.ofNat_eq_coe, small, free, more, «$block_index_names_24$fuel», «$block_index_names_25$fuel», «$block_index_names_27$fuel», «$block_index_names_28$fuel», «$block_index_names_29$fuel», «$block_index_names_30$fuel», «$block_index_names_31$fuel», «$block_index_names_32$fuel», «$block_index_names_33$fuel», UInt64.toNat_add])
    rw [cost, step]


theorem adt_name_loop (nominals constructors bound : UInt64) (k : Nat) :
    ∀ (i : UInt64) (g : Array UInt64), bound.toNat - i.toNat = k → ∀ fuel,
      «$block_index_names_14$fuel» (m := Option) (fuel + (7*k+2)) i bound nominals constructors adts aliases g
        lists missing names pool spelled_names variants =
      «$block_index_names_24$fuel» (m := Option) fuel 0 aliases.size.toUInt64 nominals constructors adts aliases
        (adtRows adts missing names nominals k i g) lists missing names pool spelled_names variants := by
  induction k with
  | zero =>
    intro i g rem fuel
    have done : ¬ i < bound := by rw [UInt64.lt_iff_toNat_lt]; omega
    simp only [«$block_index_names_14$fuel», «$block_index_names_16$fuel», decide_eq_false done,
      Bool.false_eq_true, ↓reduceIte, adtRows]
  | succ k ih =>
    intro i g rem fuel
    have more : i < bound := by rw [UInt64.lt_iff_toNat_lt]; omega
    have next := step_up i bound more
    rw [adtRows, ← ih (i+1) _ (by omega) fuel]
    have cost : fuel + (7*(k+1)+2) = (fuel + (7*k+2)) + 7 := by omega
    have step : ∀ rest,
        «$block_index_names_14$fuel» (m := Option) (rest + 7) i bound nominals constructors adts aliases g
          lists missing names pool spelled_names variants =
        «$block_index_names_14$fuel» (m := Option) rest (i+1) bound nominals constructors adts aliases
          (claim g nominals names (nameWord (adt_node adts missing i).name) i) lists missing names pool spelled_names variants := by
      intro rest
      by_cases small : nameWord (adt_node adts missing i).name < names <;>
        by_cases free : u64_at g (nominals + nameWord (adt_node adts missing i).name) = noRow <;>
        (simp only [nameWord, noRow, Int.ofNat_eq_coe] at small free
         simp [claim, nameWord, noRow, Int.ofNat_eq_coe, small, free, more, «$block_index_names_14$fuel», «$block_index_names_15$fuel», «$block_index_names_17$fuel», «$block_index_names_18$fuel», «$block_index_names_19$fuel», «$block_index_names_20$fuel», «$block_index_names_21$fuel», «$block_index_names_22$fuel», «$block_index_names_23$fuel», UInt64.toNat_add])
    rw [cost, step]



theorem function_loop (functions nominals constructors bound : UInt64)
    (fits : functions.toNat + names.toNat < 2^64) (k : Nat) :
    ∀ (i : UInt64) (g : Array UInt64), bound.toNat - i.toNat = k →
    ∃ out, Outside functions names g out ∧ ∀ fuel,
      «$block_index_names_1$fuel» (m := Option) (fuel + (9*k+2)) i bound functions nominals constructors adts
        aliases declared function_names g lists missing names pool spelled_names variants =
      «$block_index_names_14$fuel» (m := Option) fuel 0 adts.size.toUInt64 nominals constructors adts aliases out
        lists missing names pool spelled_names variants := by
  induction k with
  | zero =>
    intro i g rem
    have done : ¬ i < bound := by rw [UInt64.lt_iff_toNat_lt]; omega
    refine ⟨g, .refl .., fun fuel => ?_⟩
    simp only [«$block_index_names_1$fuel», «$block_index_names_3$fuel», decide_eq_false done,
      Bool.false_eq_true, ↓reduceIte]
  | succ k ih =>
    intro i g rem
    have more : i < bound := by rw [UInt64.lt_iff_toNat_lt]; omega
    have next := step_up i bound more
    let index := word_or declared i missing
    let name := nameWord (word_or function_names (nameWord index) missing)
    let g' := if (index != missing) = true then claim g functions names name (nameWord index) else g
    have kept : Outside functions names g g' := by
      unfold g'
      split
      · exact claim_outside _ _ _ _ _ fits
      · exact .refl ..
    obtain ⟨out, outside, run⟩ := ih (i+1) g' (by omega)
    refine ⟨out, kept.trans outside, fun fuel => ?_⟩
    have step : ∀ rest,
        «$block_index_names_1$fuel» (m := Option) (rest + 9) i bound functions nominals constructors adts
          aliases declared function_names g lists missing names pool spelled_names variants =
        «$block_index_names_1$fuel» (m := Option) rest (i+1) bound functions nominals constructors adts
          aliases declared function_names g' lists missing names pool spelled_names variants := by
      intro rest
      unfold g'
      by_cases live : (index != missing) = true <;> by_cases small : name < names <;>
        by_cases free : u64_at g (functions + name) = noRow <;>
        (unfold name index at small free
         unfold index at live
         simp only [nameWord, noRow, Int.ofNat_eq_coe] at small free live
         simp [claim, name, index, nameWord, noRow, Int.ofNat_eq_coe, live, small, free, more,
           «$block_index_names_1$fuel», «$block_index_names_2$fuel», «$block_index_names_4$fuel»,
           «$block_index_names_5$fuel», «$block_index_names_6$fuel», «$block_index_names_7$fuel»,
           «$block_index_names_8$fuel», «$block_index_names_9$fuel», «$block_index_names_10$fuel»,
           «$block_index_names_11$fuel», «$block_index_names_12$fuel», «$block_index_names_13$fuel»,
           UInt64.toNat_add])
    have cost : fuel + (9*(k+1)+2) = (fuel + (9*k+2)) + 9 := by omega
    rw [cost, step, run]

def resized (g : Array UInt64) (length : UInt64) : Array UInt64 :=
  g.extract 0 length.toNat ++ Array.replicate (length.toNat - g.size) noRow

theorem index_runs (graph : Array UInt64) :
    let first := graph.size.toUInt64
    let functions := first + 0*names
    let nominals := first + 1*names
    let constructors := first + 2*names
    let start := resized graph (first + names*3)
    functions.toNat + names.toNat < 2^64 → constructors.toNat + names.toNat < 2^64 →
    ∃ a out cost, Outside functions names start a ∧
      Outside constructors names
        (aliasRows adts aliases missing names nominals aliases.size.toUInt64.toNat 0
          (adtRows adts missing names nominals adts.size.toUInt64.toNat 0 a)) out ∧
      ∀ fuel, «index_names$fuel» (m := Option) (fuel + cost) adts aliases variants lists pool missing names
        declared function_names spelled_names graph = some ((), out) := by
  intro first functions nominals constructors start fitsF fitsC
  obtain ⟨a, inF, run1⟩ := function_loop adts aliases declared function_names lists pool spelled_names
    variants missing names functions nominals constructors declared.size.toUInt64 fitsF _ 0 start rfl
  let b := adtRows adts missing names nominals (adts.size.toUInt64.toNat - (0 : UInt64).toNat) 0 a
  let c := aliasRows adts aliases missing names nominals (aliases.size.toUInt64.toNat - (0 : UInt64).toNat) 0 b
  obtain ⟨out, cost, inC, run4⟩ := adt_loop adts lists pool spelled_names variants missing names
    constructors adts.size.toUInt64 fitsC _ 0 c rfl
  refine ⟨a, out, (((cost + (7*(aliases.size.toUInt64.toNat - (0 : UInt64).toNat)+2))
    + (7*(adts.size.toUInt64.toNat - (0 : UInt64).toNat)+2)) + (9*(declared.size.toUInt64.toNat - (0 : UInt64).toNat)+2)) + 2,
    inF, ?_, fun fuel => ?_⟩
  · simpa only [b, c, UInt64.toNat_zero, Nat.sub_zero] using inC
  have split : ∀ x y z w : Nat, fuel + ((((x + y) + z) + w) + 2) = ((((fuel + x) + y) + z) + w) + 2 :=
    fun _ _ _ _ => by omega
  rw [split]
  have entry : ∀ rest, «index_names$fuel» (m := Option) (rest + 2) adts aliases variants lists pool missing names
      declared function_names spelled_names graph =
      «$block_index_names_1$fuel» (m := Option) rest 0 declared.size.toUInt64 functions nominals constructors adts
        aliases declared function_names start lists missing names pool spelled_names variants := by
    intro rest
    simp only [«index_names$fuel», «$block_index_names_0$fuel»]
    rfl
  rw [entry, run1,
    adt_name_loop adts aliases lists pool spelled_names variants missing names nominals constructors
      adts.size.toUInt64 _ 0 a rfl,
    alias_loop adts aliases lists pool spelled_names variants missing names nominals constructors
      aliases.size.toUInt64 _ 0 b rfl]
  exact run4 fuel


def firstIn (rows : List UInt64) (name : UInt64) : UInt64 :=
  match rows.findIdx? (· == name) with
  | some j => j.toUInt64
  | none => noRow

/-- One table holds, for every name, the first of `rows` that spells it. -/
def Claimed (table names : UInt64) (rows : List UInt64) (g : Array UInt64) : Prop :=
  ∀ name, name < names → g[(table+name).toNat]? = some (firstIn rows name)

theorem slot_nat (table names name : UInt64) (small : name < names)
    (fits : table.toNat + names.toNat < 2^64) : (table+name).toNat = table.toNat + name.toNat := by
  have := UInt64.lt_iff_toNat_lt.mp small
  rw [UInt64.toNat_add, Nat.mod_eq_of_lt (by omega)]

theorem read_word (g : Array UInt64) (i : UInt64) : u64_at g i = g[i.toNat]?.getD 0 := by
  simp [u64_at, Id.run, pure]
  cases g[i.toNat]? <;> rfl

theorem row_live (j : Nat) (small : j < noRow.toNat) : j.toUInt64 ≠ noRow := by
  intro same
  have value := congrArg UInt64.toNat same
  have wide : noRow.toNat < 2^64 := noRow.toNat_lt
  rw [show j.toUInt64.toNat = j from Nat.mod_eq_of_lt (by omega)] at value
  omega

theorem first_append (rows : List UInt64) (n name : UInt64) :
    firstIn (rows ++ [n]) name =
      match rows.findIdx? (· == name) with
      | some j => j.toUInt64
      | none => if n == name then rows.length.toUInt64 else noRow := by
  unfold firstIn
  rw [List.findIdx?_append]
  cases rows.findIdx? (· == name) with
  | some j => rfl
  | none =>
    by_cases same : n == name <;> simp [List.findIdx?_cons, same]

theorem claim_next (table names name value : UInt64) (rows : List UInt64) (g : Array UInt64)
    (fits : table.toNat + names.toNat < 2^64) (short : rows.length < noRow.toNat)
    (index : value = rows.length.toUInt64) (held : Claimed table names rows g) :
    Claimed table names (rows ++ [name]) (claim g table names name value) := by
  intro other small
  rw [first_append]
  have old := held other small
  have found : ∀ j, rows.findIdx? (· == other) = some j → j.toUInt64 ≠ noRow := by
    intro j hit
    exact row_live j (Nat.lt_trans (List.findIdx?_eq_some_iff_getElem.mp hit).1 short)
  unfold claim
  split
  next take =>
    obtain ⟨inside, free⟩ := take
    have mine := held name inside
    have open_ : firstIn rows name = noRow := by
      rw [read_word, mine] at free
      exact free
    have fresh : rows.findIdx? (· == name) = none := by
      cases hit : rows.findIdx? (· == name) with
      | none => rfl
      | some j =>
        unfold firstIn at open_
        rw [hit] at open_
        exact absurd open_ (row_live j (Nat.lt_trans (List.findIdx?_eq_some_iff_getElem.mp hit).1 short))
    by_cases same : other = name
    · subst other
      have bound : (table+name).toNat < g.size := (Array.getElem?_eq_some_iff.mp mine).1
      rw [Array.getElem?_setIfInBounds_self_of_lt bound, fresh]
      simp [index]
    · have apart : (table+name).toNat ≠ (table+other).toNat := by
        rw [slot_nat _ _ _ inside fits, slot_nat _ _ _ small fits]
        intro eq
        exact same (UInt64.toNat_inj.mp (by omega))
      rw [Array.getElem?_setIfInBounds_ne apart, old]
      unfold firstIn
      cases rows.findIdx? (· == other) with
      | some j => rfl
      | none => simp [Ne.symm same]
  next keep =>
    rw [old]
    unfold firstIn
    cases hit : rows.findIdx? (· == other) with
    | some j => rfl
    | none =>
      have differ : name ≠ other := by
        intro same
        subst name
        refine keep ⟨small, ?_⟩
        rw [read_word, old]
        simp [firstIn, hit]
      simp [differ]

def adtNames : List UInt64 := adts.toList.map (fun a => nameWord a.name)
def aliasNames : List UInt64 := aliases.toList.map (fun a => nameWord a.name)

theorem adt_at (i : UInt64) (inside : i.toNat < adts.size) (ids : adts.size ≤ 2^32) :
    adt_node adts missing i = adts[i.toNat] := by
  have same : (UInt64.ofInt ↑(UInt32.ofInt ↑i.toNat).toNat).toNat = i.toNat := by
    have narrow : (UInt32.ofInt ↑i.toNat).toNat = i.toNat := by
      simp [UInt32.ofInt]; omega
    rw [narrow]
    simp [UInt64.ofInt]; omega
  simp [adt_node, Id.run, pure, same, inside]

theorem alias_at (i : UInt64) (inside : i.toNat < aliases.size) :
    alias_name_at aliases missing i = aliases[i.toNat].name := by
  simp [alias_name_at, Id.run, pure, inside]

theorem adt_rows_claimed (table : UInt64) (fits : table.toNat + names.toNat < 2^64)
    (ids : adts.size ≤ 2^32) (k : Nat) :
    ∀ (i : UInt64) (g : Array UInt64), i.toNat + k = adts.size →
    Claimed table names ((adtNames adts).take i.toNat) g →
    Claimed table names (adtNames adts) (adtRows adts missing names table k i g) := by
  induction k with
  | zero =>
    intro i g done held
    have whole : (adtNames adts).take i.toNat = adtNames adts :=
      List.take_of_length_le (by simp [adtNames]; omega)
    rwa [whole] at held
  | succ k ih =>
    intro i g rem held
    have inside : i.toNat < adts.size := by omega
    have size : adts.size < noRow.toNat := Nat.lt_of_le_of_lt ids (by decide)
    have next : (i+1).toNat = i.toNat+1 := by
      have := noRow.toNat_lt
      rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
    rw [adtRows]
    apply ih _ _ (by omega)
    have longer : (adtNames adts).take (i+1).toNat =
        (adtNames adts).take i.toNat ++ [nameWord (adt_node adts missing i).name] := by
      rw [next, adt_at adts missing i inside ids, List.take_succ_eq_append_getElem (by simpa [adtNames])]
      simp [adtNames]
    rw [longer]
    have length : ((adtNames adts).take i.toNat).length = i.toNat := by
      simp [adtNames]; omega
    exact claim_next _ _ _ _ _ _ fits (by omega) (by rw [length]; exact (UInt64.ofNat_toNat).symm) held

theorem alias_rows_claimed (table : UInt64) (fits : table.toNat + names.toNat < 2^64)
    (size : adts.size + aliases.size < noRow.toNat) (k : Nat) :
    ∀ (i : UInt64) (g : Array UInt64), i.toNat + k = aliases.size →
    Claimed table names (adtNames adts ++ (aliasNames aliases).take i.toNat) g →
    Claimed table names (adtNames adts ++ aliasNames aliases) (aliasRows adts aliases missing names table k i g) := by
  induction k with
  | zero =>
    intro i g done held
    have whole : (aliasNames aliases).take i.toNat = aliasNames aliases :=
      List.take_of_length_le (by simp [aliasNames]; omega)
    rwa [whole] at held
  | succ k ih =>
    intro i g rem held
    have inside : i.toNat < aliases.size := by omega
    have wide := noRow.toNat_lt
    have next : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
    rw [aliasRows]
    apply ih _ _ (by omega)
    have longer : adtNames adts ++ (aliasNames aliases).take (i+1).toNat =
        (adtNames adts ++ (aliasNames aliases).take i.toNat) ++ [nameWord (alias_name_at aliases missing i)] := by
      rw [next, alias_at aliases missing i inside, List.take_succ_eq_append_getElem (by simpa [aliasNames]),
        List.append_assoc]
      simp [aliasNames]
    rw [longer]
    have length : (adtNames adts ++ (aliasNames aliases).take i.toNat).length = adts.size + i.toNat := by
      simp [adtNames, aliasNames]; omega
    refine claim_next _ _ _ _ _ _ fits (by omega) ?_ held
    rw [length]
    apply UInt64.toNat_inj.mp
    have left : adts.size.toUInt64.toNat = adts.size := Nat.mod_eq_of_lt (by omega)
    rw [UInt64.toNat_add, left, Nat.mod_eq_of_lt (by omega)]
    exact (Nat.mod_eq_of_lt (by omega : adts.size + i.toNat < 2^64)).symm

theorem adtRows_outside (table : UInt64) (fits : table.toNat + names.toNat < 2^64) (k : Nat) :
    ∀ (i : UInt64) (g : Array UInt64), Outside table names g (adtRows adts missing names table k i g) := by
  induction k with
  | zero => intro i g; exact .refl ..
  | succ k ih => intro i g; rw [adtRows]; exact (claim_outside _ _ _ _ _ fits).trans (ih _ _)

theorem aliasRows_outside (table : UInt64) (fits : table.toNat + names.toNat < 2^64) (k : Nat) :
    ∀ (i : UInt64) (g : Array UInt64),
    Outside table names g (aliasRows adts aliases missing names table k i g) := by
  induction k with
  | zero => intro i g; exact .refl ..
  | succ k ih => intro i g; rw [aliasRows]; exact (claim_outside _ _ _ _ _ fits).trans (ih _ _)

theorem finRange_findIdx (n : Nat) (p : Fin n → Bool) :
    (List.finRange n).findIdx? p = ((List.finRange n).find? p).map Fin.val := by
  induction n with
  | zero => rfl
  | succ n ih =>
    rw [List.finRange_succ, List.findIdx?_cons, List.find?_cons]
    cases hit : p 0 with
    | true => rfl
    | false =>
      simp only [Bool.false_eq_true, ↓reduceIte]
      rw [List.findIdx?_map, List.find?_map, ih, Option.map_map, Option.map_map]
      rfl

theorem nameWord_beq (a b : UInt32) : (nameWord a == nameWord b) = (a == b) := by
  have value : ∀ c : UInt32, (nameWord c).toNat = c.toNat := by
    intro c
    have := c.toNat_lt
    simp [nameWord, UInt64.ofInt]; omega
  apply Bool.eq_iff_iff.mpr
  rw [beq_iff_eq, beq_iff_eq]
  refine ⟨fun same => ?_, fun same => same ▸ rfl⟩
  apply UInt32.toNat_inj.mp
  rw [← value, ← value, same]

theorem column_found {A : Type} (rows : Array A) (name : A → UInt32) (key : UInt32) :
    (rows.toList.map (fun a => nameWord (name a))).findIdx? (· == nameWord key) =
      (matching rows name key).map Fin.val := by
  have columns : rows.toList = (List.finRange rows.size).map (fun i => rows[i]) := by
    apply List.ext_getElem <;> simp
  rw [columns, List.map_map, List.findIdx?_map, matching, ← finRange_findIdx]
  congr 1
  funext i
  exact nameWord_beq _ _

/-- What a read of the nominal table answers is what the scan answers. -/
structure FirstRow (graph : Array UInt64) (key : UInt32) : Prop where
  read : table_row adts aliases graph 1 key =
    if (nominal_row adts aliases key).2 then (nominal_row adts aliases key).1 else noRow
  live : (nominal_row adts aliases key).2 = true → (nominal_row adts aliases key).1 ≠ noRow

theorem table_read (out : Array UInt64) (key : UInt32)
    (size : out.size = adts.size + aliases.size + 3*names.toNat) (fits : out.size < 2^64) :
    table_row adts aliases out 1 key =
      if nameWord key < names then u64_at out (graph_rows adts aliases + names + nameWord key)
      else noRow := by
  have rows : (graph_rows adts aliases).toNat = adts.size + aliases.size := by
    change (adts.size.toUInt64 + aliases.size.toUInt64).toNat = _
    rw [UInt64.toNat_add]
    have left : adts.size.toUInt64.toNat = adts.size := Nat.mod_eq_of_lt (by omega)
    have right : aliases.size.toUInt64.toNat = aliases.size := Nat.mod_eq_of_lt (by omega)
    rw [left, right, Nat.mod_eq_of_lt (by omega)]
  have length : out.size.toUInt64.toNat = out.size := Nat.mod_eq_of_lt fits
  have each : (out.size.toUInt64 - graph_rows adts aliases) / 3 = names := by
    apply UInt64.toNat_inj.mp
    have under : graph_rows adts aliases ≤ out.size.toUInt64 := by
      rw [UInt64.le_iff_toNat_le, rows, length]; omega
    rw [UInt64.toNat_div, UInt64.toNat_sub_of_le _ _ under, rows, length]
    change (out.size - (adts.size + aliases.size)) / 3 = names.toNat
    omega
  have one : (1 : UInt64) * names = names := UInt64.one_mul names
  by_cases small : nameWord key < names
  · have open_ : ¬ nameWord key ≥ names := by
      rw [ge_iff_le, UInt64.le_iff_toNat_le]
      have := UInt64.lt_iff_toNat_lt.mp small
      omega
    unfold nameWord at open_ small ⊢
    simp only [table_row, «$block_table_row_0», «$block_table_row_2», «$block_table_row_3», Id.run,
      pure, each, one, decide_eq_false open_, Bool.false_eq_true, ↓reduceIte, small]
  · have shut : nameWord key ≥ names := by
      rw [UInt64.lt_iff_toNat_lt] at small
      rw [ge_iff_le, UInt64.le_iff_toNat_le]
      omega
    have gone := small
    unfold nameWord at shut gone ⊢
    simp only [table_row, «$block_table_row_0», «$block_table_row_1», Id.run, pure, each,
      decide_eq_true shut, ↓reduceIte, gone]

/-- Building the index on a graph of one word per declaration keeps those words
and fills a nominal table that answers like the scan. -/
theorem index_first_row (graph : Array UInt64)
    (size : graph.size = adts.size + aliases.size)
    (ids : adts.size ≤ 2^32) (others : aliases.size ≤ 2^32)
    (fits : graph.size + 3*names.toNat < 2^64)
    (adtNamed : ∀ a ∈ adts, nameWord a.name < names)
    (aliasNamed : ∀ a ∈ aliases, nameWord a.name < names) :
    ∃ out cost, (∀ fuel, «index_names$fuel» (m := Option) (fuel + cost) adts aliases variants lists pool
        missing names declared function_names spelled_names graph = some ((), out)) ∧
      (∀ k < graph.size, out[k]? = graph[k]?) ∧ ∀ key, FirstRow adts aliases out key := by
  have length : graph.size.toUInt64.toNat = graph.size := Nat.mod_eq_of_lt (by omega)
  have times : (names*3).toNat = 3*names.toNat := by
    rw [UInt64.toNat_mul]
    change (names.toNat * 3) % 2^64 = _
    omega
  have total : (graph.size.toUInt64 + names*3).toNat = graph.size + 3*names.toNat := by
    rw [UInt64.toNat_add, times, length, Nat.mod_eq_of_lt fits]
  have zero : graph.size.toUInt64 + 0*names = graph.size.toUInt64 := by
    rw [UInt64.zero_mul, UInt64.add_zero]
  have one : graph.size.toUInt64 + 1*names = graph.size.toUInt64 + names := by
    rw [UInt64.one_mul]
  have two : (graph.size.toUInt64 + 2*names).toNat = graph.size + 2*names.toNat := by
    have double : (2*names).toNat = 2*names.toNat := by
      rw [UInt64.toNat_mul]
      change (2 * names.toNat) % 2^64 = _
      omega
    rw [UInt64.toNat_add, double, length, Nat.mod_eq_of_lt (by omega)]
  have next : (graph.size.toUInt64 + names).toNat = graph.size + names.toNat := by
    rw [UInt64.toNat_add, length, Nat.mod_eq_of_lt (by omega)]
  obtain ⟨a, out, cost, inF, inC, run⟩ := index_runs adts aliases declared function_names lists pool
    spelled_names variants missing names graph (by rw [zero, length]; omega) (by rw [two]; omega)
  rw [zero] at inF
  rw [one] at inC
  have startSize : (resized graph (graph.size.toUInt64 + names*3)).size = graph.size + 3*names.toNat := by
    simp [resized, total]
  have startKept : ∀ k < graph.size, (resized graph (graph.size.toUInt64 + names*3))[k]? = graph[k]? := by
    intro k inside
    unfold resized
    rw [Array.getElem?_append_left (by simp [total]; omega), Array.getElem?_extract,
      if_pos (by rw [total]; omega), Nat.zero_add]
  have startEmpty : ∀ k, graph.size ≤ k → k < graph.size + 3*names.toNat →
      (resized graph (graph.size.toUInt64 + names*3))[k]? = some noRow := by
    intro k low high
    unfold resized
    have kept : (graph.extract 0 (graph.size.toUInt64 + names*3).toNat).size = graph.size := by
      simp [total]
    rw [Array.getElem?_append_right (by omega), kept, total, Array.getElem?_replicate,
      if_pos (by omega)]
  have nominalFits : (graph.size.toUInt64 + names).toNat + names.toNat < 2^64 := by rw [next]; omega
  have rowsOutside : Outside (graph.size.toUInt64 + names) names a
      (aliasRows adts aliases missing names (graph.size.toUInt64 + names) aliases.size.toUInt64.toNat 0
        (adtRows adts missing names (graph.size.toUInt64 + names) adts.size.toUInt64.toNat 0 a)) :=
    (adtRows_outside adts missing names _ nominalFits _ _ _).trans
      (aliasRows_outside adts aliases missing names _ nominalFits _ _ _)
  have empty : Claimed (graph.size.toUInt64 + names) names [] a := by
    intro name small
    have under := UInt64.lt_iff_toNat_lt.mp small
    rw [slot_nat _ _ _ small nominalFits, next,
      inF.same _ (Or.inr (by rw [length]; omega)), startEmpty _ (by omega) (by omega)]
    rfl
  have adtCount : adts.size.toUInt64.toNat = adts.size := Nat.mod_eq_of_lt (by omega)
  have aliasCount : aliases.size.toUInt64.toNat = aliases.size := Nat.mod_eq_of_lt (by omega)
  have bound : adts.size + aliases.size < noRow.toNat := by
    have : noRow.toNat = 2^64 - 1 := rfl
    omega
  have first := adt_rows_claimed adts missing names (graph.size.toUInt64 + names) nominalFits ids
    adts.size.toUInt64.toNat 0 a (by rw [adtCount]; exact Nat.zero_add _) (by rw [UInt64.toNat_zero, List.take_zero]; exact empty)
  have filled := alias_rows_claimed adts aliases missing names (graph.size.toUInt64 + names) nominalFits
    bound aliases.size.toUInt64.toNat 0
    (adtRows adts missing names (graph.size.toUInt64 + names) adts.size.toUInt64.toNat 0 a)
    (by rw [aliasCount]; exact Nat.zero_add _)
    (by rw [UInt64.toNat_zero, List.take_zero, List.append_nil]; exact first)
  have outSize : out.size = graph.size + 3*names.toNat := by
    rw [inC.size, rowsOutside.size, inF.size, startSize]
  have rowsWord : graph_rows adts aliases = graph.size.toUInt64 := by
    change adts.size.toUInt64 + aliases.size.toUInt64 = _
    rw [size]
    exact (UInt64.ofNat_add _ _).symm
  refine ⟨out, cost, run, fun k inside => ?_, fun key => ?_⟩
  · rw [inC.same k (Or.inl (by rw [two]; omega)), rowsOutside.same k (Or.inl (by rw [next]; omega)),
      inF.same k (Or.inl (by rw [length]; omega)), startKept k inside]
  have scan : emittedIndex (nominal_row adts aliases key) =
      (adtNames adts ++ aliasNames aliases).findIdx? (· == nameWord key) := by
    rw [nominal_row_exact]
    simp only [adt_hit_exact, alias_hit_exact]
    change emittedIndex (declarationLookup adts aliases AdtNode.name TypeAliasNode.name key) = _
    rw [lookup_exact _ _ _ _ _ (by omega), List.findIdx?_append, adtNames, aliasNames,
      column_found, column_found]
    cases matching adts AdtNode.name key with
    | some i => rfl
    | none =>
      cases matching aliases TypeAliasNode.name key with
      | none => rfl
      | some i => simp [Nat.add_comm]
  have short : (adtNames adts ++ aliasNames aliases).length = adts.size + aliases.size := by
    simp [adtNames, aliasNames]
  have answer : table_row adts aliases out 1 key =
      firstIn (adtNames adts ++ aliasNames aliases) (nameWord key) := by
    rw [table_read adts aliases names out key (by rw [outSize, size]) (by rw [outSize]; exact fits),
      rowsWord]
    split
    next small =>
      have under := UInt64.lt_iff_toNat_lt.mp small
      have here := filled (nameWord key) small
      rw [read_word, inC.same _ (Or.inl (by rw [two, slot_nat _ _ _ small nominalFits, next]; omega)),
        here]
      rfl
    next large =>
      have none_ : (adtNames adts ++ aliasNames aliases).findIdx? (· == nameWord key) = none := by
        rw [List.findIdx?_eq_none_iff]
        intro word held
        rcases List.mem_append.mp held with held | held
        · obtain ⟨row, member, rfl⟩ := List.mem_map.mp held
          exact beq_false_of_ne (fun same => large (same ▸ adtNamed row (Array.mem_toList_iff.mp member)))
        · obtain ⟨row, member, rfl⟩ := List.mem_map.mp held
          exact beq_false_of_ne (fun same => large (same ▸ aliasNamed row (Array.mem_toList_iff.mp member)))
      simp [firstIn, none_]
  have index : ∀ j, emittedIndex (nominal_row adts aliases key) = some j →
      (nominal_row adts aliases key).2 = true ∧ (nominal_row adts aliases key).1.toNat = j := by
    intro j found
    unfold emittedIndex at found
    split at found
    next hit => exact ⟨hit, Option.some.inj found⟩
    next => cases found
  cases found : (adtNames adts ++ aliasNames aliases).findIdx? (· == nameWord key) with
  | none =>
    have miss : (nominal_row adts aliases key).2 = false := by
      rw [found] at scan
      unfold emittedIndex at scan
      split at scan
      next => cases scan
      next hit => simpa using hit
    refine ⟨?_, fun hit => absurd (miss.symm.trans hit) (by decide)⟩
    rw [answer, miss]
    simp [firstIn, found]
  | some j =>
    obtain ⟨hit, value⟩ := index j (scan.trans found)
    have below : j < noRow.toNat := by
      have := (List.findIdx?_eq_some_iff_getElem.mp found).1
      omega
    have same : (nominal_row adts aliases key).1 = j.toUInt64 := by
      apply UInt64.toNat_inj.mp
      have wide : noRow.toNat < 2^64 := noRow.toNat_lt
      rw [value]
      exact (Nat.mod_eq_of_lt (by omega : j < 2^64)).symm
    refine ⟨?_, fun _ => same ▸ row_live j below⟩
    rw [answer, hit, same]
    simp [firstIn, found]

end
end Vesper.ModalCorrespondence.NameIndex
