import ForgeExtracted
import AnvilIntegrationSafety

namespace Vesper.ForgeCorrespondence
open AnvilIntegrationSafety

-- The same ABI function is invoked for transport and execution limits.
-- This checks the extracted decision on all bits of every input word.
theorem emitted_limits (fuel memory instances clock : Bool)
    (a ac b bc c cc d dc e ec f fc g gc : UInt64) :
    request_limits fuel memory instances clock a ac b bc c cc d dc e ec f fc g gc = 0 ↔
      resourceLimits [fuel, memory, instances, clock]
        [(a.toNat, ac.toNat), (b.toNat, bc.toNat), (c.toNat, cc.toNat),
         (d.toNat, dc.toNat), (e.toNat, ec.toNat), (f.toNat, fc.toNat),
         (g.toNat, gc.toNat)] = true := by
  simp [request_limits, Id.run, pure, resourceLimits, UInt64.lt_iff_toNat_lt]
  repeat' split
  all_goals simp_all <;> omega

-- Aggregate accounting over mathematical naturals. A rejected request
-- cannot become admissible by overflowing the machine-word total.
theorem emitted_growth (aggregate current desired cap next : UInt64) :
    policy_growth aggregate current desired cap = (true, next) ↔
      current.toNat ≤ aggregate.toNat ∧ current.toNat ≤ desired.toNat ∧
      next.toNat = aggregate.toNat - current.toNat + desired.toNat ∧
      next.toNat ≤ cap.toNat := by
  simp [policy_growth, Id.run, pure, UInt64.lt_iff_toNat_lt,
    UInt64.le_iff_toNat_le, «$block_policy_growth_1»,
    «$block_policy_growth_5», «$block_policy_growth_9»]
  split
  · simp; omega
  split
  · simp; omega
  have h : current ≤ aggregate := UInt64.le_iff_toNat_le.mpr (by omega)
  have bound := UInt64.toNat_lt next
  have initial := UInt64.toNat_lt aggregate
  have request := UInt64.toNat_lt desired
  simp only [UInt64.toNat_sub_of_le _ _ h]
  by_cases fits : aggregate.toNat - current.toNat + desired.toNat < 2 ^ 64
  · rw [Nat.mod_eq_of_lt fits, ite_eq_right (by omega)]
    simp only [Prod.mk.injEq, decide_eq_true_eq, ← UInt64.toNat_inj, UInt64.toNat_add,
      UInt64.toNat_sub_of_le _ _ h, Nat.mod_eq_of_lt fits]
    omega
  · rw [Nat.mod_eq_sub_mod (Nat.le_of_not_gt fits), Nat.mod_eq_of_lt (by omega),
        ite_eq_left (by omega)]
    simp
    omega

-- The ABI status is shared by the flat and typed quotation paths.
def finishedStatus : UInt64 := 2

theorem emitted_begin (known isMacro nested packageKnown : Bool)
    (parentSession hostSession status : UInt64) :
    fg_host_check_begin_expansion known isMacro nested packageKnown parentSession hostSession status = 0 ↔
      known = true ∧ isMacro = true ∧
      (if nested then parentSession = hostSession ∧ status = finishedStatus
       else packageKnown = true) := by
  simp [fg_host_check_begin_expansion, host_check_begin_expansion, Id.run, pure, finishedStatus]
  repeat' split
  all_goals simp_all <;> omega

open TableEquations

abbrev Words := Array UInt64
abbrev Resume := UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → Words → Bool

-- Cut the one back edge at the loop test. Every other continuation
-- below is the executable successor checked by the extractor.
def grantLoop (resume : Resume) : Resume :=
  let advance := «open_$block_permitted_18» resume
  let skip := «open_$block_permitted_16» advance
  let miss := «open_$block_permitted_15» skip
  let anyArg := «open_$block_permitted_13» «open_$block_permitted_14» miss
  let effect := «open_$block_permitted_9» («open_$block_permitted_11» anyArg)
    («open_$block_permitted_12» anyArg)
  let exact := «open_$block_permitted_6» «open_$block_permitted_7» («open_$block_permitted_8» effect)
  let readGrant := «open_$block_permitted_2» («open_$block_permitted_4» exact)
    («open_$block_permitted_5» exact)
  «open_$block_permitted_1» readGrant «open_$block_permitted_3»

def grantWords : UInt64 := 2
abbrev grantWidth : Nat := grantWords.toNat
def exactGrant : UInt64 := 0
def anyArguments : UInt64 := 1
def authBase : UInt64 := 1

def grantMatches (x : Words) (base i a e : UInt64) : Bool :=
  let offset := base + 1 + i * grantWords
  let kind := wd x offset
  let index := wd x (offset + 1)
  (kind == exactGrant && index == a) || (kind == anyArguments && index == e)

theorem grant_loop_step (k : Resume) (i n e a base : UInt64) (x : Words) :
    grantLoop k i n e a base x =
      (if i < n then grantMatches x base i a e || k (i + 1) n e a base x else false) := by
  simp only [grantLoop, «open_$block_permitted_18»,
    «open_$block_permitted_16»,
    «open_$block_permitted_15»,
    «open_$block_permitted_14»,
    «open_$block_permitted_13»,
    «open_$block_permitted_12»,
    «open_$block_permitted_11»,
    «open_$block_permitted_9»,
    «open_$block_permitted_8»,
    «open_$block_permitted_7»,
    «open_$block_permitted_6»,
    «open_$block_permitted_5»,
    «open_$block_permitted_4»,
    «open_$block_permitted_2»,
    «open_$block_permitted_3»,
    «open_$block_permitted_1», Id.run, pure,
    grantMatches, grantWords, exactGrant, anyArguments, decide_eq_true_eq]
  repeat' split
  all_goals simp_all [Bool.or_eq_true, Bool.and_eq_true]

-- A complete miss takes eleven block transitions before the next loop test.
abbrev grantStride : Nat := 11

theorem fuel_step (f : Nat) (i n e a base : UInt64) (x : Words) :
    «$block_permitted_1$fuel» (f + grantStride) i n e a base x =
      (if i < n then
         if grantMatches x base i a e then some true
         else «$block_permitted_1$fuel» f (i + 1) n e a base x
       else some false) := by
  simp only [«$block_permitted_18$fuel»,
    «$block_permitted_16$fuel»,
    «$block_permitted_15$fuel»,
    «$block_permitted_14$fuel»,
    «$block_permitted_13$fuel»,
    «$block_permitted_12$fuel»,
    «$block_permitted_11$fuel»,
    «$block_permitted_9$fuel»,
    «$block_permitted_8$fuel»,
    «$block_permitted_7$fuel»,
    «$block_permitted_6$fuel»,
    «$block_permitted_5$fuel»,
    «$block_permitted_4$fuel»,
    «$block_permitted_2$fuel»,
    «$block_permitted_3$fuel»,
    «$block_permitted_1$fuel», grantMatches, grantWords, exactGrant, anyArguments, decide_eq_true_eq]
  repeat' split
  all_goals simp_all [Bool.or_eq_true, Bool.and_eq_true]

def grantScan : Nat → Resume
  | 0 => fun _ _ _ _ _ _ => false
  | rounds + 1 => grantLoop (grantScan rounds)

theorem index_next {i n : UInt64} (h : i < n) :
    (i + 1).toNat = i.toNat + 1 := by
  have bound := UInt64.toNat_lt n
  rw [UInt64.lt_iff_toNat_lt] at h
  rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]

theorem fuel_scan (rounds spare : Nat) (i n e a base : UInt64) (x : Words)
    (enough : n.toNat ≤ i.toNat + rounds) :
    «$block_permitted_1$fuel» (spare + grantStride * (rounds + 1)) i n e a base x =
      some (grantScan rounds i n e a base x) := by
  induction rounds generalizing i with
  | zero =>
    have h : ¬ i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    rw [Nat.mul_one, fuel_step, ite_eq_right h]
    rfl
  | succ r ih =>
    rw [Nat.mul_succ, ← Nat.add_assoc, fuel_step, grantScan, grant_loop_step]
    split
    · rename_i h
      rw [ih (i + 1) (by rw [index_next h]; omega)]
      cases grantMatches x base i a e <;> rfl
    · rfl

theorem scan_exact (rounds : Nat) (i n e a base : UInt64) (x : Words)
    (enough : n.toNat ≤ i.toNat + rounds) :
    grantScan rounds i n e a base x = true ↔
      ∃ j : UInt64, i ≤ j ∧ j < n ∧ grantMatches x base j a e = true := by
  induction rounds generalizing i with
  | zero =>
    simp only [grantScan, Bool.false_eq_true, false_iff, not_exists,
      UInt64.le_iff_toNat_le, UInt64.lt_iff_toNat_lt]
    intro j
    omega
  | succ r ih =>
    rw [grantScan, grant_loop_step]
    split
    · rename_i h
      rw [Bool.or_eq_true, ih (i + 1) (by rw [index_next h]; omega)]
      have step := index_next h
      simp only [UInt64.le_iff_toNat_le]
      constructor
      · rintro (hit | ⟨j, lo, hi, hit⟩)
        · exact ⟨i, Nat.le_refl _, h, hit⟩
        · exact ⟨j, by omega, hi, hit⟩
      · rintro ⟨j, lo, hi, hit⟩
        by_cases eq : j = i
        · exact .inl (eq ▸ hit)
        · rw [← UInt64.toNat_inj] at eq
          exact .inr ⟨j, by omega, hi, hit⟩
    · rename_i h
      rw [UInt64.lt_iff_toNat_lt] at h
      simp only [Bool.false_eq_true, false_iff, not_exists,
        UInt64.le_iff_toNat_le, UInt64.lt_iff_toNat_lt]
      intro j
      omega

def grantDecision (x : Words) (base a : UInt64) : Bool :=
  open_permitted («open_$block_permitted_0» (grantScan (wd x base).toNat)) x base a

-- Entry and initialization precede the loop.
abbrev grantEntryCost : Nat := 2

def grantFuel (x : Words) (base : UInt64) : Nat :=
  grantStride * ((wd x base).toNat + 1) + grantEntryCost

theorem emitted_permitted (spare : Nat) (x : Words) (base a : UInt64) :
    «permitted$fuel» (spare + grantFuel x base) x base a =
      some (grantDecision x base a) := by
  unfold grantFuel
  rw [← Nat.add_assoc]
  exact fuel_scan (wd x base).toNat spare 0 (wd x base) (wd x (wd x authBase + a)) a base x
    (by simp)

theorem grant_exact (x : Words) (base a : UInt64) :
    grantDecision x base a = true ↔
      ∃ j : UInt64, j < wd x base ∧ grantMatches x base j a (wd x (wd x authBase + a)) = true := by
  have result := scan_exact (wd x base).toNat 0 (wd x base) (wd x (wd x authBase + a)) a base x
    (by simp)
  simp only [UInt64.le_iff_toNat_le, UInt64.toNat_zero, Nat.zero_le, true_and] at result
  exact result

-- The host writes a count followed by (tag, index) pairs. State the
-- layout using unbounded offsets, independently of the machine arithmetic.
structure GrantEncoding (x : Words) (base a effect : UInt64)
    (grants : Array (UInt64 × UInt64)) : Prop where
  fits : x.size ≤ 2 ^ 64
  count : x[base.toNat]? = some grants.size.toUInt64
  endBound : base.toNat + 1 + grants.size * grantWidth ≤ x.size
  effectRow : ∃ start : UInt64, x[authBase.toNat]? = some start ∧
    x[start.toNat + a.toNat]? = some effect
  rows : ∀ i g, grants[i]? = some g →
    x[base.toNat + 1 + i * grantWidth]? = some g.1 ∧
    x[base.toNat + 1 + i * grantWidth + 1]? = some g.2

theorem word_present {x : Words} {i w : UInt64} (h : x[i.toNat]? = some w) :
    wd x i = w := by
  simp [wd, h, Id.run, pure, «Option::unwrap_or»]

variable {x : Words} {base a effect : UInt64} {grants : Array (UInt64 × UInt64)}

theorem encoded_effect (enc : GrantEncoding x base a effect grants) :
    wd x (wd x authBase + a) = effect := by
  obtain ⟨start, head, row⟩ := enc.effectRow
  rw [word_present head]
  apply word_present
  have h := (Array.getElem?_eq_some_iff.mp row).choose
  have fits := enc.fits
  rw [UInt64.toNat_add, Nat.mod_eq_of_lt (by omega)]
  exact row

theorem encoded_size (enc : GrantEncoding x base a effect grants) :
    (wd x base).toNat = grants.size := by
  have fits := enc.fits
  have last := enc.endBound
  rw [show grantWidth = 2 from rfl] at last
  rw [word_present enc.count]
  simpa [Nat.toUInt64_eq] using Nat.mod_eq_of_lt (show grants.size < 2 ^ 64 by omega)

theorem encoded_match (enc : GrantEncoding x base a effect grants)
    (j : UInt64) (g : UInt64 × UInt64) (atRow : grants[j.toNat]? = some g) :
    grantMatches x base j a effect = true ↔
      g = (exactGrant, a) ∨ g = (anyArguments, effect) := by
  have fits := enc.fits
  have last := enc.endBound
  rw [show grantWidth = 2 from rfl] at last
  have lt := (Array.getElem?_eq_some_iff.mp atRow).choose
  have off : (base + 1 + j * grantWords).toNat = base.toNat + 1 + j.toNat * 2 := by
    rw [UInt64.toNat_add, UInt64.toNat_add, UInt64.toNat_one, UInt64.toNat_mul]
    have size : grantWords.toNat = 2 := rfl
    rw [size, Nat.mod_eq_of_lt (show base.toNat + 1 < 2^64 by omega),
      Nat.mod_eq_of_lt (show j.toNat * 2 < 2^64 by omega), Nat.mod_eq_of_lt (by omega)]
  obtain ⟨kind, index⟩ := enc.rows _ _ atRow
  rw [show grantWidth = 2 from rfl, ← off] at kind index
  have next : (base + 1 + j * grantWords + 1).toNat =
      (base + 1 + j * grantWords).toNat + 1 := by
    rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
  rw [← next] at index
  cases g
  simp [grantMatches, word_present kind, word_present index]

theorem packed_grants (enc : GrantEncoding x base a effect grants) (spare : Nat) :
    «permitted$fuel» (spare + grantFuel x base) x base a = some true ↔
      (exactGrant, a) ∈ grants ∨ (anyArguments, effect) ∈ grants := by
  rw [emitted_permitted, Option.some.injEq, grant_exact, encoded_effect enc]
  simp only [UInt64.lt_iff_toNat_lt, encoded_size enc]
  constructor
  · rintro ⟨j, lt, hit⟩
    have row : grants[j.toNat]? = some grants[j.toNat] := Array.getElem?_eq_getElem lt
    have mem := Array.mem_iff_getElem?.mpr ⟨_, row⟩
    rcases (encoded_match enc _ _ row).mp hit with eq | eq
    · exact .inl (eq ▸ mem)
    · exact .inr (eq ▸ mem)
  · intro hit
    have witness : ∃ g ∈ grants, g = (exactGrant, a) ∨ g = (anyArguments, effect) := by
      rcases hit with yes | yes
      · exact ⟨_, yes, .inl rfl⟩
      · exact ⟨_, yes, .inr rfl⟩
    obtain ⟨g, mem, ok⟩ := witness
    obtain ⟨i, row⟩ := Array.mem_iff_getElem?.mp mem
    have lt := (Array.getElem?_eq_some_iff.mp row).choose
    have fits := enc.fits
    have last := enc.endBound
    rw [show grantWidth = 2 from rfl] at last
    have cast : i.toUInt64.toNat = i := by
      simpa [Nat.toUInt64_eq] using Nat.mod_eq_of_lt (show i < 2^64 by omega)
    exact ⟨i.toUInt64, cast.symm ▸ lt, (encoded_match enc _ g (by rw [cast]; exact row)).mpr ok⟩

-- Link fields of the host's expansion table and its missing-row sentinel.
def chainCount : UInt64 := 6
def parentField : UInt64 := 2
def absentRow : UInt64 := 4294967295
abbrev ChainResume := UInt64 → UInt64 → Words → Words → Unit × Words

def chainBlock (resume : ChainResume) : ChainResume :=
  let stop := «open_$block_chain_6» «open_$block_chain_2»
  let advance := «open_$block_chain_7» («open_$block_chain_8» resume)
  let branch := «open_$block_chain_5» stop advance
  «open_$block_chain_1» («open_$block_chain_3» branch) («open_$block_chain_4» branch)

-- Both the stop and advance paths traverse five blocks.
abbrev chainStride : Nat := 5
def halt (n e : UInt64) (c : Words) : Bool :=
  e == absentRow || decide (n ≤ c.size.toUInt64)

theorem chain_step (resume : ChainResume) (f : Nat) (n e : UInt64) (c x : Words) :
    chainBlock resume n e c x =
      (if halt n e c then ((), c) else resume n (expansion x e parentField) (c.push e) x) ∧
    «$block_chain_1$fuel» (f + chainStride) n e c x =
      (if halt n e c then some ((), c)
       else «$block_chain_1$fuel» f n (expansion x e parentField) (c.push e) x) := by
  by_cases endOfPath : e = absentRow <;> by_cases exhausted : n ≤ c.size.toUInt64 <;>
    simp only [chainBlock, halt, «open_$block_chain_1», «open_$block_chain_2»,
      «open_$block_chain_3», «open_$block_chain_4», «open_$block_chain_5», «open_$block_chain_6»,
      «open_$block_chain_7», «open_$block_chain_8», Id.run, pure, «$block_chain_1$fuel»,
      «$block_chain_2$fuel», «$block_chain_3$fuel», «$block_chain_4$fuel», «$block_chain_5$fuel»,
      «$block_chain_6$fuel», «$block_chain_7$fuel», «$block_chain_8$fuel», parentField] <;>
    simp_all [absentRow]

def chainRun : Nat → ChainResume
  | 0 => fun _ _ c _ => ((), c)
  | k + 1 => chainBlock (chainRun k)

def ancestors (x : Words) : Nat → UInt64 → List UInt64
  | 0, _ => []
  | k + 1, e =>
    if e = absentRow then [] else e :: ancestors x k (expansion x e parentField)

theorem chain_loop (rounds spare : Nat) (n e : UInt64) (c x : Words)
    (room : c.size + rounds = n.toNat) :
    chainRun rounds n e c x = ((), c ++ (ancestors x rounds e).toArray) ∧
    «$block_chain_1$fuel» (spare + chainStride * (rounds + 1)) n e c x =
      some (chainRun rounds n e c x) := by
  induction rounds generalizing e c with
  | zero =>
    have full : n ≤ c.size.toUInt64 := by
      rw [UInt64.le_iff_toNat_le, Nat.toUInt64_eq, UInt64.toNat_ofNat',
        Nat.mod_eq_of_lt (by have := UInt64.toNat_lt n; omega)]
      omega
    rw [Nat.mul_one, (chain_step (chainRun 0) spare n e c x).2]
    simp [chainRun, ancestors, halt, full]
  | succ k ih =>
    have remaining : ¬ n ≤ c.size.toUInt64 := by
      rw [UInt64.le_iff_toNat_le, Nat.toUInt64_eq, UInt64.toNat_ofNat',
        Nat.mod_eq_of_lt (by have := UInt64.toNat_lt n; omega)]
      omega
    rw [Nat.mul_succ, ← Nat.add_assoc, chainRun]
    obtain ⟨unroll, emitted⟩ := chain_step (chainRun k) (spare + chainStride * (k + 1)) n e c x
    rw [unroll, emitted]
    by_cases stop : e = absentRow
    · simp [halt, stop, ancestors]
    · have next := ih (expansion x e parentField) (c.push e) (by simp; omega)
      simp [halt, stop, remaining, ancestors, next.1, next.2]

def ancestorChain (x : Words) (e : UInt64) (scratch : Words) : Unit × Words :=
  open_chain («open_$block_chain_0» (chainRun (wd x chainCount).toNat)) x e scratch

abbrev chainEntryCost : Nat := 2

def ancestorFuel (x : Words) : Nat :=
  chainStride * ((wd x chainCount).toNat + 1) + chainEntryCost

theorem emitted_chain (spare : Nat) (x : Words) (e : UInt64) (scratch : Words) :
    «chain$fuel» (spare + ancestorFuel x) x e scratch = some (ancestorChain x e scratch) ∧
    (ancestorChain x e scratch).2.toList = ancestors x (wd x chainCount).toNat e := by
  obtain ⟨run, fuel⟩ := chain_loop (wd x chainCount).toNat spare (wd x chainCount) e #[] x (by simp)
  constructor
  · unfold ancestorFuel
    rw [← Nat.add_assoc]
    exact fuel
  · change (chainRun (wd x chainCount).toNat (wd x chainCount) e #[] x).2.toList = _
    simp [run]

-- The expansion table contains a count, an offset and three words per
-- expansion. The layout is stated independently of the emitted arithmetic.
def chainBase : UInt64 := 7
def policyField : UInt64 := 0
def ceilingField : UInt64 := 1
abbrev rowWidth : Nat := 3

structure ExpansionRow where
  policy : UInt64
  ceiling : UInt64
  parent : UInt64

inductive Column where
  | policy
  | ceiling
  | parent

def Column.offset : Column → UInt64
  | .policy => policyField
  | .ceiling => ceilingField
  | .parent => parentField

def Column.read : Column → ExpansionRow → UInt64
  | .policy => ExpansionRow.policy
  | .ceiling => ExpansionRow.ceiling
  | .parent => ExpansionRow.parent

structure ExpansionTable (data : Words) (rows : Array ExpansionRow) : Prop where
  fits : data.size ≤ 2 ^ 64
  count : data[chainCount.toNat]? = some rows.size.toUInt64
  table : ∃ start : UInt64, data[chainBase.toNat]? = some start ∧
    start.toNat + rows.size * rowWidth ≤ data.size ∧
    ∀ i row, rows[i]? = some row → ∀ field : Column,
      data[start.toNat + i * rowWidth + field.offset.toNat]? = some (field.read row)

variable {rows : Array ExpansionRow} {id : UInt64} {row : ExpansionRow}

theorem expansion_size (tab : ExpansionTable x rows) : (wd x chainCount).toNat = rows.size := by
  obtain ⟨start, _, last, _⟩ := tab.table
  have fits := tab.fits
  unfold rowWidth at last
  rw [word_present tab.count]
  simpa [Nat.toUInt64_eq] using Nat.mod_eq_of_lt (show rows.size < 2^64 by omega)

theorem expansion_field (tab : ExpansionTable x rows) (present : rows[id.toNat]? = some row)
    (field : Column) : expansion x id field.offset = field.read row := by
  obtain ⟨start, head, last, read⟩ := tab.table
  have within := (Array.getElem?_eq_some_iff.mp present).choose
  have fits := tab.fits
  have fieldBound : field.offset.toNat < rowWidth := by cases field <;> decide
  unfold rowWidth at last fieldBound
  change wd x (wd x chainBase + id * 3 + field.offset) = _
  rw [word_present head]
  apply word_present
  rw [UInt64.toNat_add, UInt64.toNat_add, UInt64.toNat_mul, show (3:UInt64).toNat = 3 from rfl,
      Nat.mod_eq_of_lt (show id.toNat * 3 < 2^64 by omega),
      Nat.mod_eq_of_lt (show start.toNat + id.toNat * 3 < 2^64 by omega),
      Nat.mod_eq_of_lt (by omega)]
  exact read _ _ present field

inductive ParentPath (rows : Array ExpansionRow) : UInt64 → List UInt64 → Prop where
  | stop : ParentPath rows absentRow []
  | link {id row tail} (real : id ≠ absentRow) (record : rows[id.toNat]? = some row)
      (rest : ParentPath rows row.parent tail) : ParentPath rows id (id :: tail)

theorem recorded_path (tab : ExpansionTable x rows) {path : List UInt64}
    (links : ParentPath rows id path) (room : path.length ≤ rows.size) (scratch : Words) :
    (ancestorChain x id scratch).2.toList = path := by
  rw [(emitted_chain 0 x id scratch).2, expansion_size tab]
  generalize rows.size = count at room ⊢
  induction links generalizing count with
  | stop => cases count <;> simp [ancestors]
  | link real record rest ih =>
    cases count with
    | zero => simp at room
    | succ n =>
      have next := expansion_field tab record .parent
      simp only [Column.offset, Column.read] at next
      rw [ancestors, ite_eq_right real, next, ih n (by simpa using room)]

-- The two directories are separate. An expansion indexes one row in
-- each, and the row contains the offset of the corresponding grant run.
inductive Directory where
  | macroPolicy
  | callerCeiling

def Directory.field : Directory → Column
  | .macroPolicy => .policy
  | .callerCeiling => .ceiling

def Directory.header : Directory → UInt64
  | .macroPolicy => 3
  | .callerCeiling => 5

abbrev Grants := Array (UInt64 × UInt64)

def selectedRun (x : Words) (d : Directory) (id : UInt64) : UInt64 :=
  Vesper.grants x d.header (expansion x id d.field.offset)

def Located (x : Words) (rows : Array ExpansionRow) (id a effect : UInt64)
    (d : Directory) (entries : Grants) : Prop :=
  ∃ row start base, id ≠ absentRow ∧ rows[id.toNat]? = some row ∧ d.field.read row ≠ absentRow ∧
    x[d.header.toNat]? = some (start : UInt64) ∧
    x[start.toNat + (d.field.read row).toNat]? = some base ∧
    GrantEncoding x base a effect entries

theorem selected_table (tab : ExpansionTable x rows) {d : Directory} {entries : Grants}
    (located : Located x rows id a effect d entries) :
    GrantEncoding x (selectedRun x d id) a effect entries := by
  obtain ⟨r, start, base, _, record, _, header, offset, enc⟩ := located
  unfold selectedRun
  rw [expansion_field tab record d.field]
  change GrantEncoding x (wd x (wd x d.header + d.field.read r)) a effect entries
  rw [word_present header]
  have fits := tab.fits
  have lt := (Array.getElem?_eq_some_iff.mp offset).choose
  have address : (start + d.field.read r).toNat = start.toNat + (d.field.read r).toNat := by
    rw [UInt64.toNat_add, Nat.mod_eq_of_lt (by omega)]
  rw [← address] at offset
  rw [word_present offset]
  exact enc

def matchesAuthority (entries : Grants) (a effect : UInt64) : Prop :=
  (exactGrant, a) ∈ entries ∨ (anyArguments, effect) ∈ entries

theorem chain_grants (tab : ExpansionTable x rows) {path : List UInt64}
    (links : ParentPath rows id path) (room : path.length ≤ rows.size)
    (scratch : Words) (spare : Nat) (policies : UInt64 → Grants) (ceiling : Grants)
    (macroRuns : ∀ p ∈ path, Located x rows p a effect .macroPolicy (policies p))
    (callerRun : Located x rows id a effect .callerCeiling ceiling) :
    let check := fun base => «permitted$fuel» (spare + grantFuel x base) x base a = some true
    ((∀ p ∈ (ancestorChain x id scratch).2.toList, check (selectedRun x .macroPolicy p)) ∧
      check (selectedRun x .callerCeiling id)) ↔
    ((∀ p ∈ path, matchesAuthority (policies p) a effect) ∧ matchesAuthority ceiling a effect) := by
  dsimp only
  rw [recorded_path tab links room, packed_grants (selected_table tab callerRun)]
  exact and_congr (forall_congr' fun p => forall_congr' fun member =>
    packed_grants (selected_table tab (macroRuns p member)) spare) Iff.rfl

-- The witness and denial copy loops each use three blocks per word.
-- In both loops the output may grow, while the denial vector stays fixed.
theorem denial_copy (d x : Words) (f : Nat) (i n : UInt64) (o d' o' : Words)
    (ok : «$block_check_requirement_28$fuel» f i n d o x = some ((), d', o')) :
    d' = d := by
  induction f using Nat.strongRecOn generalizing i o with
  | ind f ih =>
    match f with
    | 0 => contradiction
    | 1 => simp [«$block_check_requirement_28$fuel», «$block_check_requirement_29$fuel»,
        «$block_check_requirement_30$fuel», VesperDiverge.diverge] at ok
    | 2 =>
      simp [«$block_check_requirement_28$fuel», «$block_check_requirement_29$fuel»,
        «$block_check_requirement_31$fuel», «$block_check_requirement_30$fuel»,
        VesperDiverge.diverge] at ok
      exact ok.2.1.symm
    | f + 3 =>
      simp only [«$block_check_requirement_28$fuel», «$block_check_requirement_29$fuel»,
        «$block_check_requirement_31$fuel», «$block_check_requirement_30$fuel»,
        decide_eq_true_eq] at ok
      split at ok
      · exact ih f (by omega) _ _ ok
      · simp at ok
        exact ok.1.symm

theorem witness_copy (d x reqs : Words) (f : Nat) (i n first : UInt64) (o d' o' : Words)
    (ok : «$block_check_requirement_24$fuel» f i n first d o reqs x = some ((), d', o')) :
    d' = d := by
  induction f using Nat.strongRecOn generalizing i o with
  | ind f ih =>
    match f with
    | 0 => contradiction
    | 1 => simp [«$block_check_requirement_24$fuel», «$block_check_requirement_25$fuel»,
        «$block_check_requirement_26$fuel», VesperDiverge.diverge] at ok
    | 2 =>
      simp [«$block_check_requirement_24$fuel», «$block_check_requirement_25$fuel»,
        «$block_check_requirement_27$fuel», «$block_check_requirement_26$fuel»,
        «$block_check_requirement_28$fuel», VesperDiverge.diverge] at ok
    | f + 3 =>
      simp only [«$block_check_requirement_24$fuel», «$block_check_requirement_25$fuel»,
        «$block_check_requirement_27$fuel», «$block_check_requirement_26$fuel»,
        decide_eq_true_eq] at ok
      split at ok
      · exact ih f (by omega) _ _ ok
      · exact denial_copy d x _ _ _ _ _ _ ok

-- The report branch reaches the first witness loop after three transitions.
abbrev reportCost : Nat := 3

theorem no_denials (f : Nat) (a pos op origin : UInt64) (d o reqs x : Words) :
    «$block_check_requirement_13$fuel» (f + reportCost) a pos d op origin o reqs x =
      some ((), #[], o) ↔ d = #[] := by
  simp only [«$block_check_requirement_13$fuel», «$block_check_requirement_20$fuel»,
    «$block_check_requirement_21$fuel», «$block_check_requirement_22$fuel»]
  split
  · simp
  · constructor
    · intro ok
      exact (witness_copy d x reqs _ _ _ _ _ _ _ ok).symm
    · intro empty
      subst d
      contradiction

def GrantsFit (x : Words) (f : Nat) : Prop := ∀ b, grantFuel x b ≤ f

theorem ready_permission (f : Nat) (x : Words) (budget : GrantsFit x f)
    (extra : Nat) (base a : UInt64) :
    «permitted$fuel» (f + extra) x base a = some (grantDecision x base a) := by
  rw [← Nat.sub_add_cancel (show grantFuel x base ≤ f + extra by have := budget base; omega)]
  exact emitted_permitted _ _ _ _

def checked (x : Words) (d : Directory) (id a : UInt64) : Bool :=
  expansion x id d.field.offset == absentRow || grantDecision x (selectedRun x d id) a

def deniedBy (d : Directory) : UInt64 :=
  match d with
  | .macroPolicy => 0
  | .callerCeiling => 1

def recordDenial (x : Words) (dir : Directory) (id a : UInt64) (d : Words) : Words :=
  if checked x dir id a then d
  else (d.push (deniedBy dir)).push (expansion x id dir.field.offset)

-- Each policy consumes seven blocks. The nested permission call is
-- reached after three, leaving four more than the next iteration needs.
abbrev policyStride : Nat := 7
abbrev policyExtra : Nat := 4
abbrev rootExtra : Nat := 6
abbrev rootCost : Nat := 9

theorem policy_step (f : Nat) (x : Words) (budget : GrantsFit x f)
    (i n a pos op origin : UInt64) (c d o reqs : Words) (more : i < n) :
    «$block_check_requirement_1$fuel» (m := Option) (f + policyStride) i n a pos c d op origin o reqs x =
      «$block_check_requirement_1$fuel» f (i + 1) n a pos c
        (recordDenial x .macroPolicy (sq c i) a d) op origin o reqs x := by
  simp only [«$block_check_requirement_1$fuel», «$block_check_requirement_2$fuel»,
    «$block_check_requirement_4$fuel», «$block_check_requirement_5$fuel»,
    «$block_check_requirement_6$fuel», «$block_check_requirement_7$fuel»,
    «$block_check_requirement_8$fuel», «$block_check_requirement_9$fuel»,
    «$block_check_requirement_10$fuel», more, decide_true, ↓reduceIte,
    ready_permission f x budget policyExtra, Option.bind_eq_bind, Option.bind_some]
  simp only [recordDenial, checked, Directory.field, Column.offset, policyField,
    absentRow, selectedRun, Directory.header, deniedBy]
  repeat' split
  all_goals simp_all

theorem root_step (f : Nat) (x : Words) (budget : GrantsFit x f)
    (a pos op origin : UInt64) (c d o reqs : Words) (real : 0 < c.size.toUInt64) :
    «$block_check_requirement_3$fuel» (m := Option) (f + rootCost) a pos c d op origin o reqs x =
      «$block_check_requirement_13$fuel» (f + 3) a pos
        (recordDenial x .callerCeiling (sq c 0) a d) op origin o reqs x := by
  simp only [«$block_check_requirement_3$fuel», «$block_check_requirement_11$fuel»,
    «$block_check_requirement_14$fuel», «$block_check_requirement_15$fuel»,
    «$block_check_requirement_16$fuel», «$block_check_requirement_17$fuel»,
    «$block_check_requirement_18$fuel», «$block_check_requirement_19$fuel»,
    real, decide_true, ↓reduceIte, ready_permission f x budget rootExtra, Option.bind_eq_bind, Option.bind_some]
  simp only [recordDenial, checked, Directory.field, Column.offset, ceilingField,
    absentRow, selectedRun, Directory.header, deniedBy]
  repeat' split
  all_goals simp_all

theorem clear_record (x : Words) (dir : Directory) (id a : UInt64) (d : Words) :
    recordDenial x dir id a d = #[] ↔ d = #[] ∧ checked x dir id a = true := by
  unfold recordDenial
  split
  · simp_all
  · simp_all

-- A final loop test, the caller check and the denial report.
abbrev finalCost : Nat := 10

theorem policies_exact (f : Nat) (x : Words) (budget : GrantsFit x f)
    (i n a pos op origin : UInt64) (c d o reqs : Words) (real : 0 < c.size.toUInt64)
    (r : Nat) (room : i.toNat + r = n.toNat) :
    «$block_check_requirement_1$fuel» (f + finalCost + policyStride * r) i n a pos c d op origin o reqs x =
      some ((), #[], o) ↔
    d = #[] ∧ checked x .callerCeiling (sq c 0) a = true ∧
      ∀ j : UInt64, i ≤ j → j < n → checked x .macroPolicy (sq c j) a = true := by
  induction r generalizing i d with
  | zero =>
    have last : ¬ i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have ended : ∀ j : UInt64, i ≤ j → j < n → checked x .macroPolicy (sq c j) a = true := by
      intro j hj hn
      rw [UInt64.le_iff_toNat_le] at hj
      rw [UInt64.lt_iff_toNat_lt] at hn
      omega
    simp only [«$block_check_requirement_1$fuel»,
      last, decide_false, Bool.false_eq_true, ↓reduceIte]
    erw [root_step f x budget _ _ _ _ _ _ _ _ real, no_denials, clear_record, and_iff_left ended]
  | succ r ih =>
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have index := index_next more
    have nextBudget : GrantsFit x (f + finalCost + policyStride * r) := by
      intro b
      have := budget b
      omega
    rw [Nat.mul_succ, ← Nat.add_assoc, policy_step _ x nextBudget _ _ _ _ _ _ _ _ _ _ more,
      ih (i + 1) _ (by omega), clear_record]
    constructor
    · rintro ⟨⟨clean, hit⟩, caller, later⟩
      refine ⟨clean, caller, ?_⟩
      intro j lo hi
      by_cases eq : j = i
      · exact eq.symm ▸ hit
      rw [UInt64.le_iff_toNat_le] at lo
      rw [← UInt64.toNat_inj] at eq
      exact later j (UInt64.le_iff_toNat_le.mpr (by omega)) hi
    · rintro ⟨clean, caller, all⟩
      refine ⟨⟨clean, all i (UInt64.le_iff_toNat_le.mpr (Nat.le_refl _)) more⟩, caller, ?_⟩
      intro j lo hi
      rw [UInt64.le_iff_toNat_le] at lo
      exact all j (UInt64.le_iff_toNat_le.mpr (by omega)) hi

abbrev requirementEntryCost : Nat := 2

def requirementFuel (f : Nat) (c : Words) : Nat :=
  f + finalCost + policyStride * c.size + requirementEntryCost

theorem emitted_requirement (f : Nat) (x : Words) (budget : GrantsFit x f)
    (pos op origin : UInt64) (c d o reqs : Words)
    (nonempty : 0 < c.size) (fits : c.size < 2^64) :
    «check_requirement$fuel» (requirementFuel f c) x reqs pos op origin c d o =
      some ((), #[], o) ↔
    checked x .callerCeiling (sq c 0) (sq reqs pos) = true ∧
      ∀ p ∈ c, checked x .macroPolicy p (sq reqs pos) = true := by
  have size : c.size.toUInt64.toNat = c.size := by simpa [Nat.toUInt64_eq] using Nat.mod_eq_of_lt fits
  have real : 0 < c.size.toUInt64 := by
    rw [UInt64.lt_iff_toNat_lt, UInt64.toNat_zero, size]
    exact nonempty
  have proof := policies_exact f x budget 0 c.size.toUInt64 (sq reqs pos) pos op origin c #[] o reqs
    real c.size (by simp [size])
  simp only [UInt64.le_iff_toNat_le, UInt64.lt_iff_toNat_lt, UInt64.toNat_zero, size, Nat.zero_le,
    true_implies, true_and] at proof
  simp only [requirementFuel, «check_requirement$fuel», «$block_check_requirement_0$fuel», UInt64.add_zero]
  refine proof.trans (and_congr Iff.rfl ?_)
  constructor
  · intro all p member
    obtain ⟨i, h⟩ := Array.mem_iff_getElem?.mp member
    have lt := (Array.getElem?_eq_some_iff.mp h).choose
    have cast : i.toUInt64.toNat = i := by
      simpa [Nat.toUInt64_eq] using Nat.mod_eq_of_lt (show i < 2^64 by omega)
    have got : sq c i.toUInt64 = p := word_present (by rw [cast]; exact h)
    rw [← got]
    exact all _ (by rw [cast]; exact lt)
  · intro all j lt
    have h : c[j.toNat]? = some c[j.toNat] := Array.getElem?_eq_getElem lt
    have got : sq c j = c[j.toNat] := word_present h
    rw [got]
    exact all _ (Array.mem_iff_getElem?.mpr ⟨_, h⟩)

theorem checked_location {x : Words} {rows : Array ExpansionRow} {id a effect : UInt64}
    {dir : Directory} {entries : Grants} (tab : ExpansionTable x rows)
    (loc : Located x rows id a effect dir entries) :
    checked x dir id a = true ↔ matchesAuthority entries a effect := by
  have permit := packed_grants (selected_table tab loc) 0
  rw [emitted_permitted, Option.some.injEq] at permit
  obtain ⟨row, _, _, _, present, valid, _⟩ := loc
  simpa only [checked, Bool.or_eq_true, beq_iff_eq, expansion_field tab present,
    valid, false_or, matchesAuthority] using permit

theorem complete_requirement {x : Words} {rows : Array ExpansionRow} {id effect : UInt64}
    {tail : List UInt64} (tab : ExpansionTable x rows)
    (links : ParentPath rows id (id :: tail)) (room : (id :: tail).length ≤ rows.size)
    (f : Nat) (budget : GrantsFit x f) (pos op origin : UInt64) (scratch d o reqs : Words)
    (policies : UInt64 → Grants) (ceiling : Grants)
    (macroRuns : ∀ p ∈ id :: tail, Located x rows p (sq reqs pos) effect .macroPolicy (policies p))
    (callerRun : Located x rows id (sq reqs pos) effect .callerCeiling ceiling) :
    let c := (ancestorChain x id scratch).2
    «check_requirement$fuel» (requirementFuel f c) x reqs pos op origin c d o =
      some ((), #[], o) ↔
    matchesAuthority ceiling (sq reqs pos) effect ∧
      ∀ p ∈ id :: tail, matchesAuthority (policies p) (sq reqs pos) effect := by
  have path := recorded_path tab links room scratch
  let c := (ancestorChain x id scratch).2
  have size : c.size = (id :: tail).length := by rw [← path]; simp [c]
  have fit := UInt64.toNat_lt (wd x chainCount)
  rw [expansion_size tab] at fit
  have present : sq c 0 = id := by
    apply word_present
    rw [← Array.getElem?_toList, show c.toList = _ from path]
    rfl
  dsimp only
  rw [emitted_requirement f x budget _ _ _ _ _ _ _ (by change 0 < c.size; rw [size]; simp)
    (by change c.size < _; omega)]
  change checked _ _ (sq c 0) _ = true ∧ (∀ p ∈ c, _) ↔ _
  rw [present, checked_location tab callerRun]
  simp only [← Array.mem_toList_iff, show c.toList = _ from path]
  exact and_congr Iff.rfl (forall_congr' fun p =>
    forall_congr' fun member => checked_location tab (macroRuns p member))

abbrev Report := Unit × Words × Words
abbrev DenialCopy := UInt64 → UInt64 → Words → Words → Report
abbrev WitnessCopy := UInt64 → UInt64 → UInt64 → Words → Words → Words → Report

def copyDenials (exhausted : DenialCopy) : Nat → DenialCopy
  | 0 => exhausted
  | k + 1 =>
    «open_$block_check_requirement_28»
      («open_$block_check_requirement_29» («open_$block_check_requirement_31» (copyDenials exhausted k)))
      «open_$block_check_requirement_30»

theorem denial_state (k : Nat) (exhausted : DenialCopy) (i n : UInt64) (d o : Words)
    (enough : n.toNat - i.toNat < k) :
    (copyDenials exhausted k i n d o).2.1 = d ∧
    o.size ≤ (copyDenials exhausted k i n d o).2.2.size := by
  induction k generalizing i o with
  | zero => omega
  | succ k ih =>
    simp only [copyDenials, «open_$block_check_requirement_28», «open_$block_check_requirement_29»,
      «open_$block_check_requirement_30», «open_$block_check_requirement_31», Id.run, pure, decide_eq_true_eq]
    split
    · rename_i more
      have room : n.toNat - (i + 1).toNat < k := by
        rw [index_next more]
        rw [UInt64.lt_iff_toNat_lt] at more
        omega
      refine ⟨(ih _ _ room).1, Nat.le_trans ?_ (ih _ _ room).2⟩
      simp
    · exact ⟨rfl, Nat.le_refl _⟩

def finishDenials : DenialCopy :=
  fun i n => copyDenials (fun _ _ d o => ((), d, o)) (n.toNat + 1) i n

theorem finish_denials_state (i n : UInt64) (d o : Words) :
    (finishDenials i n d o).2.1 = d ∧
    o.size ≤ (finishDenials i n d o).2.2.size := by
  unfold finishDenials
  apply denial_state
  omega

def copyWitness (exhausted : WitnessCopy) : Nat → WitnessCopy
  | 0 => exhausted
  | k + 1 =>
    «open_$block_check_requirement_24»
      («open_$block_check_requirement_25» («open_$block_check_requirement_27» (copyWitness exhausted k)))
      («open_$block_check_requirement_26» finishDenials)

theorem witness_state (k : Nat) (exhausted : WitnessCopy) (i n first : UInt64) (d o reqs : Words)
    (enough : n.toNat - i.toNat < k) :
    (copyWitness exhausted k i n first d o reqs).2.1 = d ∧
    o.size ≤ (copyWitness exhausted k i n first d o reqs).2.2.size := by
  induction k generalizing i o with
  | zero => omega
  | succ k ih =>
    simp only [copyWitness, «open_$block_check_requirement_24», «open_$block_check_requirement_25»,
      «open_$block_check_requirement_26», «open_$block_check_requirement_27», Id.run, pure, decide_eq_true_eq]
    split
    · rename_i more
      have room : n.toNat - (i + 1).toNat < k := by
        rw [index_next more]
        rw [UInt64.lt_iff_toNat_lt] at more
        omega
      refine ⟨(ih _ _ room).1, Nat.le_trans ?_ (ih _ _ room).2⟩
      simp
    · refine ⟨(finish_denials_state _ _ _ _).1, Nat.le_trans ?_ (finish_denials_state _ _ _ _).2⟩
      simp

def finishWitness : WitnessCopy :=
  fun i n => copyWitness (fun _ _ _ d o _ => ((), d, o)) (n.toNat + 1) i n

theorem finish_witness_state (i n first : UInt64) (d o reqs : Words) :
    (finishWitness i n first d o reqs).2.1 = d ∧
    o.size ≤ (finishWitness i n first d o reqs).2.2.size := by
  unfold finishWitness
  apply witness_state
  omega


def decisionReport :=
  «open_$block_check_requirement_13» «open_$block_check_requirement_20»
    («open_$block_check_requirement_21» («open_$block_check_requirement_22» finishWitness))

theorem decision_clean (a pos op origin : UInt64) (d o reqs : Words) :
    decisionReport a pos d op origin o reqs = ((), #[], o) ↔ d = #[] := by
  simp only [decisionReport, «open_$block_check_requirement_13», «open_$block_check_requirement_20»,
    «open_$block_check_requirement_21», «open_$block_check_requirement_22», Id.run, pure]
  split
  · simp
  · constructor
    · intro ok
      have result := congrArg (fun r : Report => r.2.1) ok
      simp only [(finish_witness_state _ _ _ _ _ _).1] at result
      exact result
    · intro empty
      subst d
      contradiction

def checkRoot :=
  let next := «open_$block_check_requirement_19» decisionReport
  let denial := «open_$block_check_requirement_16» («open_$block_check_requirement_17» next)
    («open_$block_check_requirement_18» next)
  let root := «open_$block_check_requirement_11»
    («open_$block_check_requirement_14» grantDecision denial) («open_$block_check_requirement_15» denial)
  «open_$block_check_requirement_3» root («open_$block_check_requirement_12» decisionReport)

abbrev PolicyResume := UInt64 → UInt64 → UInt64 → UInt64 → Words → Words →
  UInt64 → UInt64 → Words → Words → Words → Report

def checkBlock (resume : PolicyResume) : PolicyResume :=
  let next := «open_$block_check_requirement_9» («open_$block_check_requirement_10» resume)
  let push := «open_$block_check_requirement_6» («open_$block_check_requirement_7» next)
    («open_$block_check_requirement_8» next)
  let check := «open_$block_check_requirement_2»
    («open_$block_check_requirement_4» grantDecision push) («open_$block_check_requirement_5» push)
  «open_$block_check_requirement_1» check checkRoot

theorem executable_root (x : Words) (a pos op origin : UInt64) (c d o reqs : Words)
    (real : 0 < c.size.toUInt64) :
    checkRoot a pos c d op origin o reqs x =
      decisionReport a pos (recordDenial x .callerCeiling (sq c 0) a d) op origin o reqs := by
  simp only [checkRoot, «open_$block_check_requirement_3», «open_$block_check_requirement_11»,
    «open_$block_check_requirement_14», «open_$block_check_requirement_15», «open_$block_check_requirement_16»,
    «open_$block_check_requirement_17», «open_$block_check_requirement_18», «open_$block_check_requirement_19»,
    Id.run, pure, real, decide_true, ↓reduceIte, recordDenial, checked, Directory.field, Column.offset,
    ceilingField, absentRow, selectedRun, Directory.header, deniedBy]
  repeat' split
  all_goals simp_all

theorem executable_step (x : Words) (resume : PolicyResume)
    (i n a pos op origin : UInt64) (c d o reqs : Words) (more : i < n) :
    checkBlock resume i n a pos c d op origin o reqs x =
      resume (i + 1) n a pos c (recordDenial x .macroPolicy (sq c i) a d) op origin o reqs x := by
  simp only [checkBlock, «open_$block_check_requirement_1», «open_$block_check_requirement_2»,
    «open_$block_check_requirement_4», «open_$block_check_requirement_5»,
    «open_$block_check_requirement_6», «open_$block_check_requirement_7»,
    «open_$block_check_requirement_8», «open_$block_check_requirement_9»,
    «open_$block_check_requirement_10», Id.run, pure, more, decide_true, ↓reduceIte,
    recordDenial, checked, Directory.field, Column.offset, policyField, absentRow, selectedRun,
    Directory.header, deniedBy]
  repeat' split
  all_goals simp_all

def policyRun (exhausted : PolicyResume) : Nat → PolicyResume
  | 0 => exhausted
  | k + 1 => checkBlock (policyRun exhausted k)

theorem policy_agreement (f : Nat) (x : Words) (budget : GrantsFit x f) (exhausted : PolicyResume)
    (i n a pos op origin : UInt64) (c d o reqs : Words) (real : 0 < c.size.toUInt64)
    (r : Nat) (room : i.toNat + r = n.toNat) :
    policyRun exhausted (r + 1) i n a pos c d op origin o reqs x = ((), #[], o) ↔
    «$block_check_requirement_1$fuel» (f + finalCost + policyStride * r) i n a pos c d op origin o reqs x =
      some ((), #[], o) := by
  induction r generalizing i d with
  | zero =>
    have last : ¬ i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    simp only [policyRun, checkBlock, «open_$block_check_requirement_1», Id.run, pure,
      «$block_check_requirement_1$fuel», last, decide_false, Bool.false_eq_true, ↓reduceIte]
    erw [executable_root _ _ _ _ _ _ _ _ _ real, root_step f x budget _ _ _ _ _ _ _ _ real,
      no_denials, decision_clean]
  | succ r ih =>
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have nextBudget : GrantsFit x (f + finalCost + policyStride * r) := by
      intro b
      have := budget b
      omega
    rw [Nat.mul_succ, ← Nat.add_assoc, policy_step _ x nextBudget _ _ _ _ _ _ _ _ _ _ more,
      policyRun, executable_step _ _ _ _ _ _ _ _ _ _ _ _ more]
    exact ih (i + 1) _ (by rw [index_next more]; omega)

def runRequirement (exhausted : PolicyResume) (x reqs : Words)
    (pos op origin : UInt64) (c d o : Words) : Report :=
  open_check_requirement («open_$block_check_requirement_0» (policyRun exhausted (c.size + 1)))
    x reqs pos op origin c d o

theorem requirement_agreement (f : Nat) (x : Words) (budget : GrantsFit x f) (exhausted : PolicyResume)
    (pos op origin : UInt64) (c d o reqs : Words) (positive : 0 < c.size) (fits : c.size < 2^64) :
    runRequirement exhausted x reqs pos op origin c d o = ((), #[], o) ↔
    «check_requirement$fuel» (requirementFuel f c) x reqs pos op origin c d o =
      some ((), #[], o) := by
  have size : c.size.toUInt64.toNat = c.size := by simpa [Nat.toUInt64_eq] using Nat.mod_eq_of_lt fits
  have real : 0 < c.size.toUInt64 := by
    rw [UInt64.lt_iff_toNat_lt, UInt64.toNat_zero, size]
    exact positive
  simp only [requirementFuel, «check_requirement$fuel», «$block_check_requirement_0$fuel»,
    runRequirement, open_check_requirement, «open_$block_check_requirement_0», UInt64.add_zero, Id.run, pure]
  exact policy_agreement f x budget exhausted 0 c.size.toUInt64 (sq reqs pos) pos op origin c #[] o reqs
    real c.size (by simp [size])

-- Even the longest run has at most one grant for each representable
-- position. This budget is for the kernel's fuel interpretation only.
def grantReserve : Nat := grantStride * 2 ^ 64 + grantEntryCost

theorem all_grants_fit (x : Words) : GrantsFit x grantReserve := by
  intro b
  unfold grantFuel grantReserve grantStride
  have := UInt64.toNat_lt (wd x b)
  omega

theorem authority_for_path {x : Words} {rows : Array ExpansionRow} {id effect : UInt64}
    {tail : List UInt64} (tab : ExpansionTable x rows)
    (links : ParentPath rows id (id :: tail)) (room : (id :: tail).length ≤ rows.size)
    (pos op origin : UInt64) (scratch d o reqs : Words) (exhausted : PolicyResume)
    (policies : UInt64 → Grants) (ceiling : Grants)
    (macroRuns : ∀ p ∈ id :: tail, Located x rows p (sq reqs pos) effect .macroPolicy (policies p))
    (callerRun : Located x rows id (sq reqs pos) effect .callerCeiling ceiling) :
    let c := (ancestorChain x id scratch).2
    runRequirement exhausted x reqs pos op origin c d o = ((), #[], o) ↔
    matchesAuthority ceiling (sq reqs pos) effect ∧
      ∀ p ∈ id :: tail, matchesAuthority (policies p) (sq reqs pos) effect := by
  let c := (ancestorChain x id scratch).2
  have path := recorded_path tab links room scratch
  have size : c.size = (id :: tail).length := by rw [← path]; simp [c]
  have fit := UInt64.toNat_lt (wd x chainCount)
  rw [expansion_size tab] at fit
  have budget := all_grants_fit x
  exact (requirement_agreement grantReserve x budget exhausted pos op origin c d o reqs
    (by rw [size]; simp) (by omega)).trans
      (complete_requirement tab links room grantReserve budget pos op origin scratch d o reqs
        policies ceiling macroRuns callerRun)

theorem reported_denial (a pos op origin : UInt64) (d o reqs : Words) (fits : d.size < 2^64)
    (unchanged : (decisionReport a pos d op origin o reqs).2.2 = o) :
    decisionReport a pos d op origin o reqs = ((), #[], o) := by
  rw [decision_clean]
  simp only [decisionReport, «open_$block_check_requirement_13», «open_$block_check_requirement_20»,
    «open_$block_check_requirement_21», «open_$block_check_requirement_22», Id.run, pure] at unchanged
  split at unchanged
  · rename_i zero
    have size : d.size.toUInt64.toNat = d.size := by
      simpa [Nat.toUInt64_eq] using Nat.mod_eq_of_lt fits
    rw [beq_iff_eq] at zero
    rw [zero, UInt64.toNat_zero] at size
    exact Array.size_eq_zero_iff.mp size.symm
  · have grows : ∀ i n first ds (out : Words) input,
        (finishWitness i n first ds out input).2.2 = o → o.size < out.size → False := by
      intro i n first ds out input same more
      have bound := (finish_witness_state i n first ds out input).2
      rw [same] at bound
      omega
    exact (grows _ _ _ _ _ _ unchanged (by simp; omega)).elim

abbrev denialWords : Nat := 2

theorem denial_bound (x : Words) (dir : Directory) (id a : UInt64) (d : Words) :
    (recordDenial x dir id a d).size ≤ d.size + denialWords := by
  unfold recordDenial
  split <;> simp [denialWords]

theorem visible_denials (x : Words) (exhausted : PolicyResume)
    (i n a pos op origin : UInt64) (c d o reqs : Words) (real : 0 < c.size.toUInt64)
    (r : Nat) (room : i.toNat + r = n.toNat)
    (fits : d.size + denialWords * (r + 1) < 2^64)
    (same : (policyRun exhausted (r + 1) i n a pos c d op origin o reqs x).2.2 = o) :
    policyRun exhausted (r + 1) i n a pos c d op origin o reqs x = ((), #[], o) := by
  induction r generalizing i d with
  | zero =>
    have last : ¬ i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    simp only [policyRun, checkBlock, «open_$block_check_requirement_1», Id.run, pure,
      last, decide_false, Bool.false_eq_true, ↓reduceIte] at same ⊢
    rw [executable_root _ _ _ _ _ _ _ _ _ real] at same ⊢
    apply reported_denial _ _ _ _ _ _ _ _ same
    exact Nat.lt_of_le_of_lt (denial_bound _ _ _ _ _) (by simpa using fits)
  | succ r ih =>
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    rw [policyRun, executable_step _ _ _ _ _ _ _ _ _ _ _ _ more] at same ⊢
    refine ih _ _ (by rw [index_next more]; omega) ?_ same
    have bound := denial_bound x .macroPolicy (sq c i) a d
    unfold denialWords at *
    omega

-- The caller of check_requirement observes the output buffer. A complete
-- parent table takes three words per expansion, so even a denial from
-- every parent and the caller fits in the machine-word denial count.
theorem unchanged_output {x : Words} {rows : Array ExpansionRow} {id effect : UInt64}
    {tail : List UInt64} (tab : ExpansionTable x rows)
    (links : ParentPath rows id (id :: tail)) (room : (id :: tail).length ≤ rows.size)
    (pos op origin : UInt64) (scratch d o reqs : Words) (exhausted : PolicyResume)
    (policies : UInt64 → Grants) (ceiling : Grants)
    (macroRuns : ∀ p ∈ id :: tail, Located x rows p (sq reqs pos) effect .macroPolicy (policies p))
    (callerRun : Located x rows id (sq reqs pos) effect .callerCeiling ceiling) :
    let c := (ancestorChain x id scratch).2
    (runRequirement exhausted x reqs pos op origin c d o).2.2 = o ↔
    matchesAuthority ceiling (sq reqs pos) effect ∧
      ∀ p ∈ id :: tail, matchesAuthority (policies p) (sq reqs pos) effect := by
  let c := (ancestorChain x id scratch).2
  have path := recorded_path tab links room scratch
  have size : c.size = (id :: tail).length := by rw [← path]; simp [c]
  have fit := UInt64.toNat_lt (wd x chainCount)
  rw [expansion_size tab] at fit
  have real : 0 < c.size.toUInt64 := by
    rw [UInt64.lt_iff_toNat_lt, UInt64.toNat_zero, Nat.toUInt64_eq, UInt64.toNat_ofNat',
      Nat.mod_eq_of_lt (by omega), size]
    simp
  have count : c.size.toUInt64.toNat = c.size := by
    simpa [Nat.toUInt64_eq] using Nat.mod_eq_of_lt (show c.size < 2^64 by omega)
  have capacity : denialWords * (c.size + 1) < 2^64 := by
    obtain ⟨_, _, bound, _⟩ := tab.table
    have total := tab.fits
    unfold rowWidth at bound
    unfold denialWords
    omega
  refine Iff.trans ?_ (authority_for_path tab links room pos op origin scratch d o reqs exhausted
    policies ceiling macroRuns callerRun)
  constructor
  · intro same
    simp only [runRequirement, open_check_requirement, «open_$block_check_requirement_0»,
      UInt64.add_zero, Id.run, pure] at same ⊢
    exact visible_denials x exhausted 0 c.size.toUInt64 (sq reqs pos) pos op origin c #[] o reqs
      real c.size (by simp [count]) (by simpa) same
  · intro clean
    exact congrArg (fun r : Report => r.2.2) clean

-- A declaration stamp is emitted only when both directories have entries.
-- Otherwise each absent declaration produces its own record for the row.
def missingPolicyTag : UInt64 := 1
def missingCeilingTag : UInt64 := 2
def stampTag : UInt64 := 3

def stampRow (i p c : UInt64) (out : Words) : Words :=
  if p = absentRow then
    let report := (out.push missingPolicyTag).push i
    if c = absentRow then (report.push missingCeilingTag).push i else report
  else if c = absentRow then (out.push missingCeilingTag).push i
  else (out.push stampTag).push i

abbrev StampResume := UInt64 → UInt64 → Words → Words → Unit × Words

def stampBlock (resume : StampResume) : StampResume :=
  let next := «open_$block_stamps_15» («open_$block_stamps_16» resume)
  let stamp := «open_$block_stamps_12» («open_$block_stamps_13» next) («open_$block_stamps_14» next)
  let present := «open_$block_stamps_9» («open_$block_stamps_10» stamp) («open_$block_stamps_11» stamp)
  let ceiling := «open_$block_stamps_6» («open_$block_stamps_7» present) («open_$block_stamps_8» present)
  let policy := «open_$block_stamps_2» («open_$block_stamps_4» ceiling) («open_$block_stamps_5» ceiling)
  «open_$block_stamps_1» policy «open_$block_stamps_3»

-- Every combination of present and absent entries takes eleven blocks.
abbrev stampStride : Nat := 11
abbrev stampExit : Nat := 2
abbrev stampEntry : Nat := 2

theorem stamp_step (resume : StampResume) (f : Nat) (i n : UInt64) (out x : Words)
    (more : i < n) :
    let report := stampRow i (expansion x i policyField) (expansion x i ceilingField) out
    stampBlock resume i n out x = resume (i + 1) n report x ∧
    «$block_stamps_1$fuel» (m := Option) (f + stampStride) i n out x =
      «$block_stamps_1$fuel» f (i + 1) n report x := by
  by_cases p : expansion x i policyField = absentRow <;>
    by_cases c : expansion x i ceilingField = absentRow <;>
    simp only [stampBlock, stampRow, «open_$block_stamps_1»,
      «open_$block_stamps_2»,
      «open_$block_stamps_3»,
      «open_$block_stamps_4»,
      «open_$block_stamps_5»,
      «open_$block_stamps_6»,
      «open_$block_stamps_7»,
      «open_$block_stamps_8»,
      «open_$block_stamps_9»,
      «open_$block_stamps_10»,
      «open_$block_stamps_11»,
      «open_$block_stamps_12»,
      «open_$block_stamps_13»,
      «open_$block_stamps_14»,
      «open_$block_stamps_15»,
      «open_$block_stamps_16»,
      «$block_stamps_1$fuel»,
      «$block_stamps_2$fuel»,
      «$block_stamps_3$fuel»,
      «$block_stamps_4$fuel»,
      «$block_stamps_5$fuel»,
      «$block_stamps_6$fuel»,
      «$block_stamps_7$fuel»,
      «$block_stamps_8$fuel»,
      «$block_stamps_9$fuel»,
      «$block_stamps_10$fuel»,
      «$block_stamps_11$fuel»,
      «$block_stamps_12$fuel»,
      «$block_stamps_13$fuel»,
      «$block_stamps_14$fuel»,
      «$block_stamps_15$fuel»,
      «$block_stamps_16$fuel»,
      Id.run, pure, policyField, ceilingField, missingPolicyTag, missingCeilingTag, stampTag] <;>
    simp_all [absentRow, policyField, ceilingField]

def stampRun (exhausted : StampResume) : Nat → StampResume
  | 0 => exhausted
  | k + 1 => stampBlock (stampRun exhausted k)

def stampRows : List ExpansionRow → UInt64 → Words → Words
  | [], _, out => out
  | row :: rest, i, out => stampRows rest (i + 1) (stampRow i row.policy row.ceiling out)

theorem stamp_loop {x : Words} {rows : Array ExpansionRow} (tab : ExpansionTable x rows)
    (exhausted : StampResume) (spare : Nat) (i n : UInt64) (out : Words)
    (suffix : List ExpansionRow) (room : i.toNat + suffix.length = n.toNat)
    (read : ∀ j row, suffix[j]? = some row → rows[i.toNat + j]? = some row) :
    stampRun exhausted (suffix.length + 1) i n out x = ((), stampRows suffix i out) ∧
    «$block_stamps_1$fuel» (spare + stampExit + stampStride * suffix.length) i n out x =
      some ((), stampRows suffix i out) := by
  induction suffix generalizing i out with
  | nil =>
    have done : ¬ i < n := by
      simp only [List.length_nil, Nat.add_zero] at room
      simp [UInt64.lt_iff_toNat_lt, room]
    simp only [List.length_nil, stampRun, stampBlock, «open_$block_stamps_1»,
      «open_$block_stamps_3», Id.run, pure, stampRows, Nat.mul_zero, Nat.add_zero,
      «$block_stamps_1$fuel», «$block_stamps_3$fuel»]
    simp [done]
  | cons row rest ih =>
    simp only [List.length_cons] at room ⊢
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have head : rows[i.toNat]? = some row := by simpa using read 0 row (by simp)
    have tail := ih (i + 1) (stampRow i row.policy row.ceiling out)
      (by rw [index_next more]; omega) (by
        intro j r h
        rw [index_next more, show i.toNat + 1 + j = i.toNat + (j + 1) by omega]
        exact read (j + 1) r (by simpa))
    have step := stamp_step (stampRun exhausted (rest.length + 1))
      (spare + stampExit + stampStride * rest.length) i n out x more
    simp only [← show Column.policy.offset = policyField from rfl,
      ← show Column.ceiling.offset = ceilingField from rfl,
      expansion_field tab head, Column.read] at step
    rw [stampRun, Nat.mul_succ, ← Nat.add_assoc, step.1, step.2]
    exact tail

def runStamps (exhausted : StampResume) (x out : Words) : Unit × Words :=
  open_stamps («open_$block_stamps_0» (stampRun exhausted ((wd x chainCount).toNat + 1))) x out

def stampFuel (x : Words) : Nat :=
  stampExit + stampStride * (wd x chainCount).toNat + stampEntry

theorem emitted_stamps {x : Words} {rows : Array ExpansionRow} (tab : ExpansionTable x rows)
    (exhausted : StampResume) (spare : Nat) (out : Words) :
    runStamps exhausted x out = ((), stampRows rows.toList 0 out) ∧
    «stamps$fuel» (spare + stampFuel x) x out = some ((), stampRows rows.toList 0 out) := by
  have trace := stamp_loop tab exhausted spare 0 (wd x chainCount) out rows.toList
    (by simp [expansion_size tab]) (by simp)
  rw [Array.length_toList, ← expansion_size tab] at trace
  unfold stampFuel
  rw [← Nat.add_assoc, ← Nat.add_assoc]
  exact trace

-- Traverse records in their packed order. Each witness has two words per
-- step. The independent layout theorem below rules out wrapped offsets.
def countField : UInt64 := 1
def firstRecord : UInt64 := 2

def offsets (reqs : Words) : UInt64 → Nat → List UInt64
  | _, 0 => []
  | pos, k + 1 => pos :: offsets reqs (next_record reqs pos) k

def lookupRecord (reqs : Words) (pos : UInt64) (k : Nat) (a : UInt64) : Option UInt64 :=
  (offsets reqs pos k).find? fun p => sq reqs p == a

def addOffset (o : Words) : Option UInt64 → Words
  | none => o
  | some pos => o.push pos

abbrev OrderResume := UInt64 → UInt64 → UInt64 → Words → Words → Words → Unit × Words
abbrev SearchResume := UInt64 → UInt64 → UInt64 → UInt64 → OrderResume

def searchBlock (resume : OrderResume) (again : SearchResume) : SearchResume :=
  let done := «open_$block_record_order_6» («open_$block_record_order_12» resume)
  let more := «open_$block_record_order_8» («open_$block_record_order_9»
    («open_$block_record_order_11» again))
  let check := «open_$block_record_order_5» («open_$block_record_order_7» done) more
  «open_$block_record_order_4» check done

def searchRun (exhausted : SearchResume) (resume : OrderResume) : Nat → SearchResume
  | 0 => exhausted
  | k + 1 => searchBlock resume (searchRun exhausted resume k)

abbrev searchStride : Nat := 5
abbrev searchExit : Nat := 3

theorem search_records (exhausted : SearchResume) (resume : OrderResume) (spare : Nat)
    (i n j limit a pos count : UInt64) (o reqs sorted : Words)
    (k : Nat) (room : j.toNat + k = limit.toNat) :
    let out := addOffset o (lookupRecord reqs pos k a)
    searchRun exhausted resume (k + 1) i n j limit a pos count o reqs sorted =
        resume (i + 1) n count out reqs sorted ∧
    ∃ left, spare ≤ left ∧
      «$block_record_order_4$fuel» (m := Option) (spare + searchExit + searchStride * k)
        i n j limit a pos count o reqs sorted =
      «$block_record_order_1$fuel» left (i + 1) n count out reqs sorted := by
  induction k generalizing j pos with
  | zero =>
    have done : ¬ j < limit := by simp [UInt64.lt_iff_toNat_lt, ← room]
    refine ⟨?_, spare, Nat.le_refl _, ?_⟩ <;>
      simp only [searchRun, searchBlock, «open_$block_record_order_4», «open_$block_record_order_6»,
        «open_$block_record_order_12», Id.run, pure, «$block_record_order_4$fuel», «$block_record_order_6$fuel», «$block_record_order_12$fuel»] <;>
      simp [done, lookupRecord, offsets, addOffset]
  | succ k ih =>
    have more : j < limit := by rw [UInt64.lt_iff_toNat_lt]; omega
    rw [Nat.mul_succ, ← Nat.add_assoc]
    by_cases hit : sq reqs pos = a
    · refine ⟨?_, spare + searchExit + searchStride * k, by omega, ?_⟩ <;>
        simp only [searchRun, searchBlock, «open_$block_record_order_4», «open_$block_record_order_5»,
          «open_$block_record_order_6», «open_$block_record_order_7», «open_$block_record_order_12»,
          Id.run, pure, «$block_record_order_4$fuel», «$block_record_order_5$fuel»,
          «$block_record_order_6$fuel», «$block_record_order_7$fuel», «$block_record_order_12$fuel»] <;>
        simp [more, hit, lookupRecord, offsets, addOffset]
    · obtain ⟨step, left, bound, fuel⟩ := ih (j + 1) (next_record reqs pos)
        (by rw [index_next more]; omega)
      refine ⟨?_, left, bound, ?_⟩
      · rw [searchRun]
        simp only [searchBlock, «open_$block_record_order_4», «open_$block_record_order_5»,
          «open_$block_record_order_8», «open_$block_record_order_9», «open_$block_record_order_11»,
          Id.run, pure]
        simpa [more, hit, lookupRecord, offsets] using step
      · simp only [«$block_record_order_4$fuel», «$block_record_order_5$fuel»,
          «$block_record_order_8$fuel», «$block_record_order_9$fuel», «$block_record_order_11$fuel»]
        simpa [more, hit, lookupRecord, offsets] using fuel

def orderBlock (stop : SearchResume) (resume : OrderResume) : OrderResume :=
  fun i n count =>
    let find := searchRun stop resume (count.toNat + 1)
    «open_$block_record_order_1» («open_$block_record_order_2» find)
      «open_$block_record_order_3» i n count

def orderRun (stop : SearchResume) (exhausted : OrderResume) : Nat → OrderResume
  | 0 => exhausted
  | k + 1 => orderBlock stop (orderRun stop exhausted k)

abbrev orderExit : Nat := 2
abbrev orderStart : Nat := 2
def orderStride (count : UInt64) := searchExit + searchStride * count.toNat + orderStart

theorem order_loop (stop : SearchResume) (exhausted : OrderResume) (spare : Nat)
    (i n count : UInt64) (o reqs sorted : Words) (keys : List UInt64)
    (room : i.toNat + keys.length = n.toNat)
    (read : ∀ j a, keys[j]? = some a → sorted[i.toNat + j]? = some a) :
    let out := o ++ (keys.filterMap (lookupRecord reqs firstRecord count.toNat)).toArray
    orderRun stop exhausted (keys.length + 1) i n count o reqs sorted = ((), out) ∧
    «$block_record_order_1$fuel» (spare + orderExit + orderStride count * keys.length)
      i n count o reqs sorted = some ((), out) := by
  induction keys generalizing i o spare with
  | nil =>
    have done : ¬ i < n := by simp [UInt64.lt_iff_toNat_lt, ← room]
    simp only [List.length_nil, orderRun, orderBlock, «open_$block_record_order_1»,
      «open_$block_record_order_3», Id.run, pure, Nat.mul_zero, Nat.add_zero,
      «$block_record_order_1$fuel», «$block_record_order_3$fuel»]
    simp [done]
  | cons a rest ih =>
    simp only [List.length_cons] at room ⊢
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have head : sq sorted i = a := word_present (by simpa using read 0 a (by simp))
    let fuel := spare + orderExit + orderStride count * rest.length
    obtain ⟨step, left, bound, emitted⟩ := search_records stop (orderRun stop exhausted (rest.length + 1))
      fuel i n 0 count a firstRecord count o reqs sorted count.toNat (by simp)
    obtain ⟨extra, extraEq⟩ := Nat.exists_eq_add_of_le bound
    have next := ih (spare + extra) (i + 1)
      (addOffset o (lookupRecord reqs firstRecord count.toNat a))
      (by rw [index_next more]; omega) (by
        intro j v h
        rw [index_next more, show i.toNat + 1 + j = i.toNat + (j + 1) by omega]
        exact read (j + 1) v (by simpa))
    have leftEq : spare + extra + orderExit + orderStride count * rest.length = left := by
      unfold fuel at extraEq
      omega
    rw [leftEq] at next
    have cost : spare + orderExit + orderStride count * (rest.length + 1) =
        fuel + searchExit + searchStride * count.toNat + orderStart := by
      rw [Nat.mul_succ, ← Nat.add_assoc]
      simp [fuel, orderStride, Nat.add_assoc]
    rw [cost, orderRun]
    simp only [orderBlock, «open_$block_record_order_1», «open_$block_record_order_2», Id.run, pure,
      «$block_record_order_1$fuel», «$block_record_order_2$fuel», more, decide_true, ite_true, head]
    rw [show (2 : UInt64) = firstRecord from rfl, step, emitted, next.1, next.2]
    cases h : lookupRecord reqs firstRecord count.toNat a <;>
      simp [h, addOffset]

abbrev orderEntry : Nat := 2

def ordered (stop : SearchResume) (exhausted : OrderResume) (reqs sorted scratch : Words) :
    Unit × Words :=
  open_record_order («open_$block_record_order_0» (orderRun stop exhausted (sorted.size + 1)))
    reqs sorted scratch

def orderFuel (reqs sorted : Words) : Nat :=
  orderExit + orderStride (sq reqs countField) * sorted.size + orderEntry

theorem emitted_order (stop : SearchResume) (exhausted : OrderResume) (spare : Nat)
    (reqs sorted scratch : Words) (fits : sorted.size < 2^64) :
    «record_order$fuel» (spare + orderFuel reqs sorted) reqs sorted scratch =
      some (ordered stop exhausted reqs sorted scratch) ∧
    (ordered stop exhausted reqs sorted scratch).2.toList =
      sorted.toList.filterMap (lookupRecord reqs firstRecord (sq reqs countField).toNat) := by
  have trace := order_loop stop exhausted spare 0 sorted.size.toUInt64 (sq reqs countField) #[]
    reqs sorted sorted.toList (by simp [Nat.toUInt64_eq, Nat.mod_eq_of_lt fits]) (by simp)
  rw [Array.length_toList] at trace
  unfold orderFuel
  rw [← Nat.add_assoc, ← Nat.add_assoc]
  change «$block_record_order_1$fuel» _ 0 sorted.size.toUInt64 (sq reqs countField) #[] reqs sorted =
    some (orderRun stop exhausted (sorted.size + 1) 0 sorted.size.toUInt64
      (sq reqs countField) #[] reqs sorted) ∧ _
  rw [trace.2, trace.1]
  change _ ∧ (orderRun stop exhausted (sorted.size + 1) 0 sorted.size.toUInt64
      (sq reqs countField) #[] reqs sorted).2.toList = _
  simp [trace.1]


theorem selected_authorities (reqs : Words) (pos : UInt64) (k : Nat) (keys : List UInt64)
    (a : UInt64) :
    a ∈ (keys.filterMap (lookupRecord reqs pos k)).map (sq reqs) ↔
      a ∈ keys ∧ a ∈ (offsets reqs pos k).map (sq reqs) := by
  constructor
  · intro recorded
    obtain ⟨p, included, rfl⟩ := List.mem_map.mp recorded
    obtain ⟨b, key, found⟩ := List.mem_filterMap.mp included
    have same : sq reqs p = b := beq_iff_eq.mp (List.find?_some (p := fun v => sq reqs v == b) found)
    exact ⟨same.symm ▸ key, List.mem_map.mpr ⟨p, List.mem_of_find?_eq_some found, rfl⟩⟩
  · rintro ⟨key, existsPos⟩
    obtain ⟨p, included, eq⟩ := List.mem_map.mp existsPos
    cases found : lookupRecord reqs pos k a with
    | none => exact False.elim (List.find?_eq_none.mp found p included (beq_iff_eq.mpr eq))
    | some q =>
      exact List.mem_map.mpr ⟨q, List.mem_filterMap.mpr ⟨a, key, found⟩,
        beq_iff_eq.mp (List.find?_some (p := fun v => sq reqs v == a) found)⟩

abbrev recordHeader : Nat := 2
abbrev witnessWidth : Nat := 2

inductive PackedRecords (reqs : Words) : Nat → List UInt64 → Prop where
  | done (endPos : Nat) : PackedRecords reqs endPos []
  | more {pos : Nat} {a steps : UInt64} {rest : List UInt64}
      (authority : reqs[pos]? = some a) (length : reqs[pos + 1]? = some steps)
      (fits : pos + recordHeader + steps.toNat * witnessWidth ≤ reqs.size)
      (tail : PackedRecords reqs (pos + recordHeader + steps.toNat * witnessWidth) rest) :
      PackedRecords reqs pos (a :: rest)

theorem advance_record {reqs : Words} {pos : Nat} {steps : UInt64}
    (fits : reqs.size < 2^64) (length : reqs[pos + 1]? = some steps)
    (bound : pos + recordHeader + steps.toNat * witnessWidth ≤ reqs.size) :
    pos.toUInt64.toNat = pos ∧ next_record reqs pos.toUInt64 =
      (pos + recordHeader + steps.toNat * witnessWidth).toUInt64 := by
  unfold recordHeader witnessWidth at bound
  have cast : pos.toUInt64.toNat = pos := by
    simp [Nat.toUInt64_eq, Nat.mod_eq_of_lt (show pos < 2^64 by omega)]
  have step : sq reqs (pos.toUInt64 + 1) = steps := by
    apply word_present
    rwa [UInt64.toNat_add, UInt64.toNat_one, cast, Nat.mod_eq_of_lt (by omega)]
  have next : next_record reqs pos.toUInt64 =
      (pos + recordHeader + steps.toNat * witnessWidth).toUInt64 := by
    change pos.toUInt64 + 2 + sq reqs (pos.toUInt64 + 1) * 2 = _
    rw [step]
    apply UInt64.toNat_inj.mp
    rw [UInt64.toNat_add, UInt64.toNat_add, UInt64.toNat_mul, cast]
    simp only [recordHeader, witnessWidth, Nat.toUInt64_eq, UInt64.toNat_ofNat',
      show (2 : UInt64).toNat = 2 from rfl]
    omega
  exact ⟨cast, next⟩

theorem packed_offsets {reqs : Words} {pos : Nat} {keys : List UInt64}
    (encoded : PackedRecords reqs pos keys) (fits : reqs.size < 2^64) :
    (offsets reqs pos.toUInt64 keys.length).map (sq reqs) = keys := by
  induction encoded with
  | done => simp [offsets]
  | @more pos a steps rest head length bound _ ih =>
    obtain ⟨cast, next⟩ := advance_record fits length bound
    have read : sq reqs pos.toUInt64 = a := word_present (by rwa [cast])
    simp only [List.length_cons, offsets, List.map_cons, read, next, ih]

theorem order_coverage (stop : SearchResume) (exhausted : OrderResume) (reqs sorted scratch : Words)
    (keys : List UInt64) (count : (sq reqs countField).toNat = keys.length)
    (encoded : PackedRecords reqs firstRecord.toNat keys) (fits : reqs.size < 2^64)
    (room : sorted.size < 2^64) (a : UInt64) :
    a ∈ (ordered stop exhausted reqs sorted scratch).2.toList.map (sq reqs) ↔
      a ∈ sorted.toList ∧ a ∈ keys := by
  rw [(emitted_order stop exhausted 0 reqs sorted scratch room).2, count, selected_authorities]
  exact and_congr_right fun _ => by
    have packed := packed_offsets encoded fits
    rw [show firstRecord.toNat.toUInt64 = firstRecord from rfl] at packed
    rw [packed]

-- Both copy loops take three blocks per word. Their initial bounds fit
-- in a machine word, so the permission reserve covers both loops together.
abbrev copyStride : Nat := 3

theorem denial_fuel (k f : Nat) (exhausted : DenialCopy) (i n : UInt64) (d o x : Words)
    (enough : n.toNat - i.toNat < k) :
    «$block_check_requirement_28$fuel» (f + copyStride * k) i n d o x =
      some (copyDenials exhausted k i n d o) := by
  induction k generalizing i o with
  | zero => omega
  | succ k ih =>
    rw [Nat.mul_succ, ← Nat.add_assoc, copyDenials]
    simp only [«open_$block_check_requirement_28», «open_$block_check_requirement_29»,
      «open_$block_check_requirement_30», «open_$block_check_requirement_31», Id.run, pure,
      «$block_check_requirement_28$fuel», «$block_check_requirement_29$fuel»,
      «$block_check_requirement_30$fuel», «$block_check_requirement_31$fuel», decide_eq_true_eq]
    split
    · rename_i more
      apply ih
      rw [index_next more]
      rw [UInt64.lt_iff_toNat_lt] at more
      omega
    · rfl

abbrev copyReserve : Nat := copyStride * 2^64

theorem denial_complete (f : Nat) (i n : UInt64) (d o x : Words) (enough : copyReserve ≤ f) :
    «$block_check_requirement_28$fuel» f i n d o x = some (finishDenials i n d o) := by
  have fits : copyStride * (n.toNat + 1) ≤ f := by
    have := UInt64.toNat_lt n
    unfold copyReserve copyStride at *
    omega
  rw [← Nat.sub_add_cancel fits]
  exact denial_fuel _ _ _ _ _ _ _ _ (by omega)

theorem witness_fuel (k f : Nat) (exhausted : WitnessCopy) (i n first : UInt64)
    (d o reqs x : Words) (enough : n.toNat - i.toNat < k) (reserve : copyReserve ≤ f) :
    «$block_check_requirement_24$fuel» (f + copyStride * k) i n first d o reqs x =
      some (copyWitness exhausted k i n first d o reqs) := by
  induction k generalizing i o with
  | zero => omega
  | succ k ih =>
    rw [Nat.mul_succ, ← Nat.add_assoc, copyWitness]
    simp only [«open_$block_check_requirement_24», «open_$block_check_requirement_25»,
      «open_$block_check_requirement_26», «open_$block_check_requirement_27», Id.run, pure,
      «$block_check_requirement_24$fuel», «$block_check_requirement_25$fuel»,
      «$block_check_requirement_26$fuel», «$block_check_requirement_27$fuel», decide_eq_true_eq]
    split
    · rename_i more
      apply ih
      rw [index_next more]
      rw [UInt64.lt_iff_toNat_lt] at more
      omega
    · apply denial_complete
      omega

theorem witness_complete (f : Nat) (i n first : UInt64) (d o reqs x : Words)
    (enough : copyReserve + copyReserve ≤ f) :
    «$block_check_requirement_24$fuel» f i n first d o reqs x =
      some (finishWitness i n first d o reqs) := by
  have fits : copyStride * (n.toNat + 1) ≤ copyReserve := by
    have := UInt64.toNat_lt n
    unfold copyReserve copyStride
    omega
  rw [← Nat.sub_add_cancel (show copyStride * (n.toNat + 1) ≤ f by omega)]
  exact witness_fuel _ _ _ _ _ _ _ _ _ _ (by omega) (by omega)

theorem decision_fuel (f : Nat) (a pos op origin : UInt64) (d o reqs x : Words)
    (enough : grantReserve ≤ f) :
    «$block_check_requirement_13$fuel» (f + reportCost) a pos d op origin o reqs x =
      some (decisionReport a pos d op origin o reqs) := by
  simp only [decisionReport, «open_$block_check_requirement_13», «open_$block_check_requirement_20»,
    «open_$block_check_requirement_21», «open_$block_check_requirement_22», Id.run, pure,
    «$block_check_requirement_13$fuel», «$block_check_requirement_20$fuel»,
    «$block_check_requirement_21$fuel», «$block_check_requirement_22$fuel»]
  split
  · rfl
  · apply witness_complete
    exact Nat.le_trans (by decide : copyReserve + copyReserve ≤ grantReserve) enough

theorem policy_fuel (f : Nat) (x : Words) (exhausted : PolicyResume)
    (i n a pos op origin : UInt64) (c d o reqs : Words) (real : 0 < c.size.toUInt64)
    (r : Nat) (room : i.toNat + r = n.toNat) (enough : grantReserve ≤ f) :
    «$block_check_requirement_1$fuel» (f + finalCost + policyStride * r) i n a pos c d op origin o reqs x =
      some (policyRun exhausted (r + 1) i n a pos c d op origin o reqs x) := by
  have budget : GrantsFit x f := fun b => Nat.le_trans (all_grants_fit x b) enough
  induction r generalizing i d with
  | zero =>
    have last : ¬ i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    simp only [policyRun, checkBlock, «open_$block_check_requirement_1», Id.run, pure,
      «$block_check_requirement_1$fuel», last, decide_false, Bool.false_eq_true, ↓reduceIte]
    erw [executable_root _ _ _ _ _ _ _ _ _ real, root_step f x budget _ _ _ _ _ _ _ _ real]
    exact decision_fuel f _ _ _ _ _ _ _ _ enough
  | succ r ih =>
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have nextBudget : GrantsFit x (f + finalCost + policyStride * r) := by
      intro b
      have := budget b
      omega
    rw [Nat.mul_succ, ← Nat.add_assoc, policy_step _ x nextBudget _ _ _ _ _ _ _ _ _ _ more,
      policyRun, executable_step _ _ _ _ _ _ _ _ _ _ _ _ more]
    exact ih (i + 1) _ (by rw [index_next more]; omega)

def checkReserve := grantReserve + finalCost + policyStride * 2^64 + requirementEntryCost

theorem requirement_fuel (f : Nat) (x : Words) (exhausted : PolicyResume)
    (pos op origin : UInt64) (c d o reqs : Words) (positive : 0 < c.size)
    (fits : c.size < 2^64) (enough : checkReserve ≤ f) :
    «check_requirement$fuel» f x reqs pos op origin c d o =
      some (runRequirement exhausted x reqs pos op origin c d o) := by
  have size : c.size.toUInt64.toNat = c.size := by simpa [Nat.toUInt64_eq] using Nat.mod_eq_of_lt fits
  have real : 0 < c.size.toUInt64 := by rw [UInt64.lt_iff_toNat_lt, UInt64.toNat_zero, size]; exact positive
  unfold checkReserve policyStride at enough
  let spare := f - (finalCost + policyStride * c.size + requirementEntryCost)
  have cost : f = requirementFuel spare c := by
    unfold requirementFuel spare policyStride
    omega
  rw [cost]
  simp only [runRequirement, open_check_requirement, «open_$block_check_requirement_0»,
    requirementFuel, «check_requirement$fuel», «$block_check_requirement_0$fuel»,
    UInt64.add_zero, Id.run, pure]
  exact policy_fuel spare x exhausted 0 c.size.toUInt64 (sq reqs pos) pos op origin c #[] o reqs
    real c.size (by simp [size]) (by
      apply Nat.le_sub_of_add_le
      rw [← Nat.add_assoc, ← Nat.add_assoc]
      exact Nat.le_trans (Nat.add_le_add_right (Nat.add_le_add_left
        (Nat.mul_le_mul_left policyStride (Nat.le_of_lt fits)) _) _) enough)

-- An operation checks every selected record at every recorded origin.
-- Any denial grows the report. Later checks cannot undo that growth.
def Marks (before after : Words) (ok : Prop) : Prop :=
  (after = before ↔ ok) ∧ (after = before ∨ before.size < after.size)

theorem marks_then {a b c : Words} {p q : Prop} (first : Marks a b p) (next : Marks b c q) :
    Marks a c (p ∧ q) := by
  unfold Marks at *
  obtain ⟨left, same | more⟩ := first
  · subst b
    exact ⟨by simp [left.mp rfl, next.1], next.2⟩
  · have no : ¬p := fun ok => by rw [left.mpr ok] at more; omega
    have grows : a.size < c.size := by
      rcases next.2 with eq | gt
      · rwa [eq]
      · omega
    exact ⟨⟨fun h => by rw [h] at grows; omega, fun h => (no h.1).elim⟩, Or.inr grows⟩

theorem decision_grows (a pos op origin : UInt64) (d o reqs : Words) :
    let after := (decisionReport a pos d op origin o reqs).2.2
    after = o ∨ o.size < after.size := by
  simp only [decisionReport, «open_$block_check_requirement_13», «open_$block_check_requirement_20»,
    «open_$block_check_requirement_21», «open_$block_check_requirement_22», Id.run, pure]
  split
  · exact Or.inl rfl
  · exact Or.inr (Nat.lt_of_lt_of_le (by simp; omega) (finish_witness_state _ _ _ _ _ _).2)

theorem policy_grows (x : Words) (exhausted : PolicyResume)
    (i n a pos op origin : UInt64) (c d o reqs : Words) (real : 0 < c.size.toUInt64)
    (r : Nat) (room : i.toNat + r = n.toNat) :
    let after := (policyRun exhausted (r + 1) i n a pos c d op origin o reqs x).2.2
    after = o ∨ o.size < after.size := by
  induction r generalizing i d with
  | zero =>
    have last : ¬ i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    simp only [policyRun, checkBlock, «open_$block_check_requirement_1», Id.run, pure,
      last, decide_false, Bool.false_eq_true, ↓reduceIte]
    rw [executable_root _ _ _ _ _ _ _ _ _ real]
    exact decision_grows _ _ _ _ _ _ _
  | succ r ih =>
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    rw [policyRun, executable_step _ _ _ _ _ _ _ _ _ _ _ _ more]
    exact ih _ _ (by rw [index_next more]; omega)

structure AuthorityTable where
  effect : UInt64 → UInt64
  policies : UInt64 → Grants
  ceiling : UInt64 → Grants
  parents : UInt64 → List UInt64

def AuthorityTable.permits (t : AuthorityTable) (id a : UInt64) : Prop :=
  matchesAuthority (t.ceiling id) a (t.effect a) ∧
    ∀ p ∈ id :: t.parents id, matchesAuthority (t.policies p) a (t.effect a)

structure Recorded (t : AuthorityTable) (x : Words) (rows : Array ExpansionRow)
    (id a : UInt64) : Prop where
  links : ParentPath rows id (id :: t.parents id)
  room : (id :: t.parents id).length ≤ rows.size
  macros : ∀ p ∈ id :: t.parents id, Located x rows p a (t.effect a) .macroPolicy (t.policies p)
  caller : Located x rows id a (t.effect a) .callerCeiling (t.ceiling id)

theorem marks_record {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow}
    (tab : ExpansionTable x rows) (id pos op origin : UInt64) (scratch d o reqs : Words)
    (exhausted : PolicyResume) (valid : Recorded t x rows id (sq reqs pos)) :
    let c := (ancestorChain x id scratch).2
    Marks o (runRequirement exhausted x reqs pos op origin c d o).2.2 (t.permits id (sq reqs pos)) := by
  let c := (ancestorChain x id scratch).2
  have path := recorded_path tab valid.links valid.room scratch
  have size : c.size = (id :: t.parents id).length := by rw [← path]; simp [c]
  have fit := UInt64.toNat_lt (wd x chainCount)
  rw [expansion_size tab] at fit
  have bound := Nat.lt_of_le_of_lt valid.room fit
  have count : c.size.toUInt64.toNat = c.size := by
    simpa [Nat.toUInt64_eq] using Nat.mod_eq_of_lt (show c.size < 2^64 by omega)
  have real : 0 < c.size.toUInt64 := by
    rw [UInt64.lt_iff_toNat_lt, UInt64.toNat_zero, count, size]
    simp
  refine ⟨unchanged_output tab valid.links valid.room pos op origin scratch d o reqs exhausted
    t.policies (t.ceiling id) valid.macros valid.caller, ?_⟩
  simp only [runRequirement, open_check_requirement, «open_$block_check_requirement_0»,
    UInt64.add_zero, Id.run, pure]
  exact policy_grows x exhausted 0 c.size.toUInt64 (sq reqs pos) pos op origin c #[] o reqs
    real c.size (by simp [count])

abbrev DispatchResult := Unit × Words × Words × Words
abbrev OriginResume := UInt64 → UInt64 → Words → Words → UInt64 → Words → Words →
  Words → UInt64 → Words → DispatchResult
abbrev RecordResume := UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → Words → Words →
  UInt64 → Words → Words → Words → UInt64 → Words → DispatchResult

def runRecords (stop : RecordResume) (policy : PolicyResume) (resume : OriginResume) :
    Nat → RecordResume
  | 0 => stop
  | r + 1 =>
    let more := «open_$block_dispatch_requirements_7» (runRecords stop policy resume r)
    let check := «open_$block_dispatch_requirements_5» (runRequirement policy) more
    let next := «open_$block_dispatch_requirements_6» («open_$block_dispatch_requirements_8» resume)
    «open_$block_dispatch_requirements_4» check next

theorem all_records {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow}
    (tab : ExpansionTable x rows) (stop : RecordResume) (policy : PolicyResume)
    (resume : OriginResume) (id i j limit n op row : UInt64)
    (scratch d order o reqs : Words) (positions : List UInt64) (later : Prop)
    (room : i.toNat + positions.length = limit.toNat)
    (read : ∀ k p, positions[k]? = some p → order[i.toNat + k]? = some p)
    (valid : ∀ p ∈ positions, Recorded t x rows id (sq reqs p))
    (next : ∀ c d out, Marks out (resume (j + 1) n c d op order out reqs row x).2.2.2 later) :
    let c := (ancestorChain x id scratch).2
    let run := runRecords stop policy resume (positions.length + 1)
    Marks o (run i j limit n j c d op order o reqs row x).2.2.2
      ((∀ p ∈ positions, t.permits id (sq reqs p)) ∧ later) := by
  induction positions generalizing i d o with
  | nil =>
    have done : ¬ i < limit := by simp [UInt64.lt_iff_toNat_lt, ← room]
    simp only [List.length_nil, runRecords, «open_$block_dispatch_requirements_4»,
      «open_$block_dispatch_requirements_6», «open_$block_dispatch_requirements_8»,
      Id.run, pure, done, decide_false, Bool.false_eq_true, ↓reduceIte]
    simpa using next (ancestorChain x id scratch).2 d o
  | cons p rest ih =>
    simp only [List.length_cons] at room ⊢
    have more : i < limit := by rw [UInt64.lt_iff_toNat_lt]; omega
    have head : sq order i = p := word_present (by simpa using read 0 p (by simp))
    have check := marks_record tab id p op j scratch d o reqs policy (valid p (by simp))
    let result := runRequirement policy x reqs p op j (ancestorChain x id scratch).2 d o
    have tail := ih (i + 1) result.2.1 result.2.2 (by rw [index_next more]; omega) (by
        intro k v h
        rw [index_next more, show i.toNat + 1 + k = i.toNat + (k + 1) by omega]
        exact read (k + 1) v (by simpa)) (fun q h => valid q (by simp [h]))
    rw [runRecords]
    simp only [«open_$block_dispatch_requirements_4», «open_$block_dispatch_requirements_5»,
      «open_$block_dispatch_requirements_7», Id.run, pure, more, decide_true, ↓reduceIte, head]
    simpa only [List.forall_mem_cons, and_assoc] using marks_then check tail

def runOrigins (done : OriginResume) (stop : RecordResume) (policy : PolicyResume) :
    Nat → OriginResume
  | 0 => done
  | k + 1 => fun j n c d op order =>
    let next := runOrigins done stop policy k
    let records := runRecords stop policy next (order.size + 1)
    let begin := «open_$block_dispatch_requirements_2» ancestorChain records
    «open_$block_dispatch_requirements_1» begin «open_$block_dispatch_requirements_3» j n c d op order

def firstOrigin : UInt64 := 6

theorem all_origins {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow}
    (tab : ExpansionTable x rows) (done : OriginResume) (stop : RecordResume)
    (policy : PolicyResume) (j n op row : UInt64) (c d order o reqs : Words)
    (fits : order.size < 2^64) (origins : List UInt64) (room : j.toNat + origins.length = n.toNat)
    (read : ∀ k id, origins[k]? = some id → x[row.toNat + firstOrigin.toNat + (j.toNat + k)]? = some id)
    (valid : ∀ id ∈ origins, ∀ p ∈ order.toList, Recorded t x rows id (sq reqs p)) :
    let run := runOrigins done stop policy (origins.length + 1)
    Marks o (run j n c d op order o reqs row x).2.2.2
      (∀ id ∈ origins, ∀ p ∈ order.toList, t.permits id (sq reqs p)) := by
  induction origins generalizing j c d o with
  | nil =>
    have ended : ¬ j < n := by simp [UInt64.lt_iff_toNat_lt, ← room]
    simp only [List.length_nil, runOrigins, «open_$block_dispatch_requirements_1»,
      «open_$block_dispatch_requirements_3», Id.run, pure, ended, decide_false, Bool.false_eq_true, ↓reduceIte]
    simp [Marks]
  | cons id rest ih =>
    simp only [List.length_cons] at room ⊢
    have more : j < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have head : wd x (row + firstOrigin + j) = id := by
      have present := read 0 id (by simp)
      simp only [Nat.add_zero] at present
      have within := (Array.getElem?_eq_some_iff.mp present).choose
      have length := tab.fits
      apply word_present
      rwa [UInt64.toNat_add, UInt64.toNat_add, Nat.mod_eq_of_lt (by omega), Nat.mod_eq_of_lt (by omega)]
    have next := all_records tab stop policy (runOrigins done stop policy (rest.length + 1))
      id 0 j order.size.toUInt64 n op row c d order o reqs order.toList
      (∀ e ∈ rest, ∀ p ∈ order.toList, t.permits e (sq reqs p))
      (by simp [Nat.toUInt64_eq, Nat.mod_eq_of_lt fits]) (by simp) (valid id (by simp)) (by
        intro c' d' out
        exact ih (j + 1) c' d' out (by rw [index_next more]; omega) (by
          intro k v h
          rw [index_next more, show j.toNat + 1 + k = j.toNat + (k + 1) by omega]
          exact read (k + 1) v (by simpa)) (fun e h => valid e (by simp [h])))
    rw [runOrigins]
    simp only [«open_$block_dispatch_requirements_1», «open_$block_dispatch_requirements_2»,
      Id.run, pure, more, decide_true, ↓reduceIte, ← show firstOrigin = 6 from rfl, head]
    simpa only [List.forall_mem_cons, Array.length_toList] using next

def dispatch (done : OriginResume) (stop : RecordResume) (policy : PolicyResume)
    (x reqs order : Words) (op row n : UInt64) (c d o : Words) : DispatchResult :=
  open_dispatch_requirements
    («open_$block_dispatch_requirements_0» (runOrigins done stop policy (n.toNat + 1)))
    x reqs order op row n c d o

abbrev recordStride : Nat := 3
abbrev recordExit : Nat := 3

theorem records_fuel (f : Nat) (x : Words) (stop : RecordResume) (policy : PolicyResume)
    (resume : OriginResume) (i j limit n op row : UInt64)
    (c d order o reqs : Words) (r : Nat) (room : i.toNat + r = limit.toNat)
    (real : 0 < r → 0 < c.size ∧ c.size < 2^64) (enough : checkReserve ≤ f)
    (next : ∀ d o, «$block_dispatch_requirements_1$fuel» f (j + 1) n c d op order o reqs row x =
      some (resume (j + 1) n c d op order o reqs row x)) :
    «$block_dispatch_requirements_4$fuel» (f + recordExit + recordStride * r)
      i j limit n j c d op order o reqs row x =
      some (runRecords stop policy resume (r + 1) i j limit n j c d op order o reqs row x) := by
  induction r generalizing i d o with
  | zero =>
    have done : ¬ i < limit := by rw [UInt64.lt_iff_toNat_lt]; omega
    simp only [runRecords, «open_$block_dispatch_requirements_4», «open_$block_dispatch_requirements_6»,
      «open_$block_dispatch_requirements_8», «$block_dispatch_requirements_4$fuel»,
      «$block_dispatch_requirements_6$fuel», «$block_dispatch_requirements_8$fuel»,
      Id.run, pure, done, decide_false, Bool.false_eq_true, ↓reduceIte]
    exact next _ _
  | succ r ih =>
    have more : i < limit := by rw [UInt64.lt_iff_toNat_lt]; omega
    have bounds := real (by omega)
    rw [Nat.mul_succ, ← Nat.add_assoc, runRecords]
    have check := requirement_fuel (f + recordExit + recordStride * r + 1) x policy
      (sq order i) op j c d o reqs bounds.1 bounds.2 (by omega)
    simp only [«open_$block_dispatch_requirements_4», «open_$block_dispatch_requirements_5»,
      «open_$block_dispatch_requirements_7», «$block_dispatch_requirements_4$fuel»,
      «$block_dispatch_requirements_5$fuel», «$block_dispatch_requirements_7$fuel»,
      Id.run, pure, more, decide_true, ↓reduceIte, check, Option.bind_eq_bind, Option.bind_some]
    exact ih (i + 1) _ _ (by rw [index_next more]; omega) (fun _ => bounds)

abbrev originExit : Nat := 2
abbrev originStart : Nat := 2

def originStride (order : Words) : Nat := recordExit + recordStride * order.size + originStart

theorem origins_fuel (f : Nat) (x : Words) (done : OriginResume) (stop : RecordResume)
    (policy : PolicyResume) (j n op row : UInt64) (c d order o reqs : Words) (r : Nat)
    (room : j.toNat + r = n.toNat) (fits : order.size < 2^64)
    (real : ∀ i, j ≤ i → i < n → ∀ scratch, 0 < order.size →
      let path := (ancestorChain x (wd x (row + firstOrigin + i)) scratch).2
      0 < path.size ∧ path.size < 2^64)
    (checks : checkReserve ≤ f) (parents : ancestorFuel x ≤ f) :
    «$block_dispatch_requirements_1$fuel» (f + originExit + originStride order * r)
      j n c d op order o reqs row x =
      some (runOrigins done stop policy (r + 1) j n c d op order o reqs row x) := by
  induction r generalizing j c d o with
  | zero =>
    have ended : ¬ j < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    simp only [Nat.mul_zero, Nat.add_zero, runOrigins, «open_$block_dispatch_requirements_1», «open_$block_dispatch_requirements_3»,
      «$block_dispatch_requirements_1$fuel», «$block_dispatch_requirements_3$fuel»,
      Id.run, pure, ended, decide_false, Bool.false_eq_true, ↓reduceIte]
  | succ r ih =>
    have more : j < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    let left := f + originExit + originStride order * r
    let inner := left + recordExit + recordStride * order.size
    have cost : f + originExit + originStride order * (r + 1) = inner + originStart := by
      rw [Nat.mul_succ, ← Nat.add_assoc]
      simp [inner, left, originStride, Nat.add_assoc]
    let id := wd x (row + firstOrigin + j)
    have chain : «chain$fuel» inner x id c = some (ancestorChain x id c) := by
      rw [← Nat.sub_add_cancel (show ancestorFuel x ≤ inner by unfold inner left; omega)]
      exact (emitted_chain _ _ _ _).1
    have records := records_fuel left x stop policy (runOrigins done stop policy (r + 1))
      0 j order.size.toUInt64 n op row (ancestorChain x id c).2 d order o reqs order.size
      (by simp [Nat.toUInt64_eq, Nat.mod_eq_of_lt fits]) (real j (by exact UInt64.le_refl _) more c)
      (by unfold left; omega) (by
        intro d' o'
        exact ih (j + 1) _ d' o' (by rw [index_next more]; omega)
          (fun i ge lt => real i (by
            rw [UInt64.le_iff_toNat_le, index_next more] at ge
            rw [UInt64.le_iff_toNat_le]; omega) lt))
    rw [cost, runOrigins]
    simp only [«open_$block_dispatch_requirements_1», «open_$block_dispatch_requirements_2»,
      «$block_dispatch_requirements_1$fuel», «$block_dispatch_requirements_2$fuel»,
      Id.run, pure, more, decide_true, ↓reduceIte, ← show firstOrigin = 6 from rfl, ← show id =
        wd x (row + firstOrigin + j) from rfl, chain, Option.bind_eq_bind, Option.bind_some]
    exact records

abbrev dispatchEntry : Nat := 2

def dispatchFuel (x order : Words) (n : UInt64) (spare : Nat := 0) :=
  checkReserve + ancestorFuel x + spare + originExit + originStride order * n.toNat + dispatchEntry

structure Routed (t : AuthorityTable) (rows : Array ExpansionRow)
    (id : UInt64) : Prop where
  links : ParentPath rows id (id :: t.parents id)
  room : (id :: t.parents id).length ≤ rows.size

theorem dispatch_ready {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow}
    (tab : ExpansionTable x rows) (done : OriginResume) (stop : RecordResume)
    (policy : PolicyResume) (search : SearchResume) (sort : OrderResume)
    (n op row : UInt64) (c d sorted scratch o reqs : Words)
    (fits : sorted.size < 2^64) (origins keys : List UInt64) (room : origins.length = n.toNat)
    (read : ∀ k id, origins[k]? = some id → x[row.toNat + firstOrigin.toNat + k]? = some id)
    (count : (sq reqs countField).toNat = keys.length)
    (encoded : PackedRecords reqs firstRecord.toNat keys) (size : reqs.size < 2^64)
    (complete : ∀ a ∈ keys, a ∈ sorted.toList)
    (valid : ∀ id ∈ origins, ∀ _ ∈ keys, Routed t rows id) (spare : Nat := 0) :
    let order := (ordered search sort reqs sorted scratch).2
    let run := dispatch done stop policy x reqs order op row n c d o
    «dispatch_requirements$fuel» (dispatchFuel x order n spare) x reqs order op row n c d o = some run := by
  let order := (ordered search sort reqs sorted scratch).2
  have coverage (a : UInt64) : a ∈ order.toList.map (sq reqs) ↔ a ∈ keys := by
    rw [order_coverage search sort reqs sorted scratch keys count encoded size fits]
    exact ⟨And.right, fun h => ⟨complete _ h, h⟩⟩
  have small : order.size < 2^64 := by
    rw [← Array.length_toList, (emitted_order search sort 0 reqs sorted scratch fits).2]
    exact Nat.lt_of_le_of_lt (List.length_filterMap_le _ _) (by simpa using fits)
  have real : ∀ i : UInt64, 0 ≤ i → i < n → ∀ z, 0 < order.size →
      let path := (ancestorChain x (wd x (row + firstOrigin + i)) z).2
      0 < path.size ∧ path.size < 2^64 := by
    intro i _ lt z nonempty
    have within : i.toNat < origins.length := by rwa [room, ← UInt64.lt_iff_toNat_lt]
    have present := read i.toNat origins[i.toNat] (by simp)
    have head : wd x (row + firstOrigin + i) = origins[i.toNat] := by
      have field := (Array.getElem?_eq_some_iff.mp present).choose
      have length := tab.fits
      apply word_present
      rwa [UInt64.toNat_add, UInt64.toNat_add, Nat.mod_eq_of_lt (by omega), Nat.mod_eq_of_lt (by omega)]
    have selected : sq reqs order[0] ∈ keys := (coverage _).mp <|
      List.mem_map.mpr ⟨_, by simp, rfl⟩
    have encodedPath := valid _ (List.getElem_mem within) _ selected
    have path := recorded_path tab encodedPath.links encodedPath.room z
    have fit := UInt64.toNat_lt (wd x chainCount)
    rw [expansion_size tab] at fit
    have bound := Nat.lt_of_le_of_lt encodedPath.room fit
    rw [head]
    rw [← path] at bound
    have positive := congrArg List.length path
    simp at positive bound
    constructor <;> omega
  exact origins_fuel (checkReserve + ancestorFuel x + spare) x done stop policy 0 n op row c d order o reqs
    n.toNat (by simp) small real (by omega) (by omega)

theorem dispatch_authorities {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow}
    (tab : ExpansionTable x rows) (done : OriginResume) (stop : RecordResume)
    (policy : PolicyResume) (search : SearchResume) (sort : OrderResume)
    (n op row : UInt64) (c d sorted scratch o reqs : Words)
    (fits : sorted.size < 2^64) (origins keys : List UInt64) (room : origins.length = n.toNat)
    (read : ∀ k id, origins[k]? = some id → x[row.toNat + firstOrigin.toNat + k]? = some id)
    (count : (sq reqs countField).toNat = keys.length)
    (encoded : PackedRecords reqs firstRecord.toNat keys) (size : reqs.size < 2^64)
    (complete : ∀ a ∈ keys, a ∈ sorted.toList)
    (valid : ∀ id ∈ origins, ∀ a ∈ keys, Recorded t x rows id a) (spare : Nat := 0) :
    let order := (ordered search sort reqs sorted scratch).2
    let run := dispatch done stop policy x reqs order op row n c d o
    «dispatch_requirements$fuel» (dispatchFuel x order n spare) x reqs order op row n c d o = some run ∧
      (run.2.2.2 = o ↔ ∀ id ∈ origins, ∀ a ∈ keys, t.permits id a) := by
  let order := (ordered search sort reqs sorted scratch).2
  have coverage (a : UInt64) : a ∈ order.toList.map (sq reqs) ↔ a ∈ keys := by
    rw [order_coverage search sort reqs sorted scratch keys count encoded size fits]
    exact ⟨And.right, fun h => ⟨complete _ h, h⟩⟩
  have small : order.size < 2^64 := by
    rw [← Array.length_toList, (emitted_order search sort 0 reqs sorted scratch fits).2]
    exact Nat.lt_of_le_of_lt (List.length_filterMap_le _ _) (by simpa using fits)
  have trace := all_origins tab done stop policy 0 n op row c d order o reqs small origins
    (by simp [room]) (by simpa using read) (by
      intro id present p hp
      exact valid id present _ ((coverage _).mp (List.mem_map.mpr ⟨p, hp, rfl⟩)))
  rw [room] at trace
  constructor
  · exact dispatch_ready tab done stop policy search sort n op row c d sorted scratch o reqs
      fits origins keys room read count encoded size complete
      (fun id hi a ha => ⟨(valid id hi a ha).links, (valid id hi a ha).room⟩) spare
  refine trace.1.trans ?_
  constructor
  · intro accepted id present a ha
    obtain ⟨p, hp, rfl⟩ := List.mem_map.mp ((coverage a).mpr ha)
    exact accepted id present p hp
  · intro accepted id present p hp
    exact accepted id present _ ((coverage _).mp (List.mem_map.mpr ⟨p, hp, rfl⟩))

-- Moving a key into the one vacant slot changes the slot's index
-- but preserves all keys outside it.
def outside (s : Words) (slot : Nat) (a : UInt64) : Prop :=
  ∃ j, slot ≠ j ∧ s[j]? = some a

theorem fill_slot (s : Words) (i : Nat) (v a : UInt64) (room : i < s.size) :
    a ∈ s.setIfInBounds i v ↔ a = v ∨ outside s i a := by
  rw [Array.mem_iff_getElem?]
  constructor
  · rintro ⟨j, h⟩
    by_cases same : i = j
    · subst j
      exact Or.inl (by simpa [room, eq_comm] using h)
    · exact Or.inr ⟨j, same, by rwa [Array.getElem?_setIfInBounds_ne same] at h⟩
  · rintro (rfl | ⟨j, ne, h⟩)
    · exact ⟨i, by simp [room]⟩
    · exact ⟨j, by rwa [Array.getElem?_setIfInBounds_ne ne]⟩

theorem move_slot (s : Words) (i j : Nat) (v a : UInt64) (room : i < s.size)
    (ne : i ≠ j) (read : s[j]? = some v) :
    outside (s.setIfInBounds i v) j a ↔ outside s i a := by
  constructor
  · rintro ⟨k, different, present⟩
    by_cases old : i = k
    · subst k
      exact ⟨j, ne, by simpa [Array.getElem?_setIfInBounds, room, read] using present⟩
    · exact ⟨k, old, by rwa [Array.getElem?_setIfInBounds_ne old] at present⟩
  · rintro ⟨k, different, present⟩
    by_cases old : j = k
    · subst k
      exact ⟨i, Ne.symm ne, by simpa [Array.getElem?_setIfInBounds, room, read] using present⟩
    · exact ⟨k, old, by rwa [Array.getElem?_setIfInBounds_ne different]⟩

theorem push_slot (s : Words) (v a : UInt64) : outside (s.push v) s.size a ↔ a ∈ s := by
  rw [Array.mem_iff_getElem?]
  constructor
  · rintro ⟨j, ne, present⟩
    exact ⟨j, by simpa [Array.getElem?_push, Ne.symm ne] using present⟩
  · rintro ⟨j, present⟩
    have room := (Array.getElem?_eq_some_iff.mp present).choose
    exact ⟨j, by omega, by simpa [Array.getElem?_push, Nat.ne_of_lt room] using present⟩

theorem previous_key {s : Words} {k : UInt64} (positive : 0 < k.toNat)
    (room : k.toNat ≤ s.size) :
    (k - 1).toNat + 1 = k.toNat ∧ s[(k - 1).toNat]? = some (sq s (k - 1)) := by
  have prior : (k - 1).toNat + 1 = k.toNat := by
    rw [UInt64.toNat_sub_of_le _ _ (by rw [UInt64.le_iff_toNat_le, UInt64.toNat_one]; omega),
      UInt64.toNat_one]
    omega
  have present := Array.getElem?_eq_getElem (xs := s) (i := (k - 1).toNat) (by omega)
  exact ⟨prior, by rw [present]; exact congrArg some (word_present present).symm⟩

abbrev ShiftResume := UInt64 → UInt64 → Words → UInt64 → Unit × Words
abbrev shiftStride : Nat := 3

def shiftRun (stop : ShiftResume) : Nat → ShiftResume
  | 0 => stop
  | r + 1 =>
    let write := «open_$block_set_insert_17» «open_$block_set_insert_16»
    let move := «open_$block_set_insert_18» («open_$block_set_insert_19» (shiftRun stop r))
    «open_$block_set_insert_15» write move

theorem shift_keys (stop : ShiftResume) (r f : Nat) (k i : UInt64) (s : Words) (v : UInt64)
    (room : k.toNat < s.size) (target : i.toNat ≤ k.toNat) (enough : k.toNat < r) :
    let run := shiftRun stop r k i s v
    «$block_set_insert_15$fuel» (f + shiftStride * r) k i s v = some run ∧
    run.2.size = s.size ∧ ∀ a, a ∈ run.2 ↔ a = v ∨ outside s k.toNat a := by
  induction r generalizing s k with
  | zero => omega
  | succ r ih =>
    rw [Nat.mul_succ, ← Nat.add_assoc, shiftRun]
    simp only [«open_$block_set_insert_15», «open_$block_set_insert_17», «open_$block_set_insert_16»,
      «open_$block_set_insert_18», «open_$block_set_insert_19», Id.run, pure,
      «$block_set_insert_15$fuel», «$block_set_insert_17$fuel», «$block_set_insert_16$fuel»,
      «$block_set_insert_18$fuel», «$block_set_insert_19$fuel», decide_eq_true_eq]
    split
    · rename_i done
      have same : k = i := UInt64.toNat_inj.mp (by rw [UInt64.le_iff_toNat_le] at done; omega)
      subst i
      exact ⟨rfl, Array.size_setIfInBounds, fun a => fill_slot s _ v a room⟩
    · rename_i more
      rw [UInt64.le_iff_toNat_le] at more
      obtain ⟨prior, read⟩ := previous_key (k := k) (s := s) (by omega) (by omega)
      have step := ih (k - 1) (s.setIfInBounds k.toNat (sq s (k - 1)))
        (by rw [Array.size_setIfInBounds]; omega) (by omega) (by omega)
      simpa only [Array.size_setIfInBounds, move_slot s _ _ _ _ room (by omega) read] using step

def Inserted (s : Words) (v : UInt64) (result : Unit × Words) : Prop :=
  result.2.size ≤ s.size + 1 ∧ ∀ a, a ∈ result.2 ↔ a = v ∨ a ∈ s

theorem insert_shift (stop : ShiftResume) (f : Nat) (n i : UInt64) (s : Words) (v : UInt64)
    (size : n.toNat = s.size) (target : i.toNat ≤ n.toNat)
    (enough : shiftStride * (n.toNat + 1) ≤ f) :
    let run := shiftRun stop (n.toNat + 1) n i (s.push v) v
    «$block_set_insert_15$fuel» f n i (s.push v) v = some run ∧ Inserted s v run := by
  rw [← Nat.sub_add_cancel enough]
  have step := shift_keys stop (n.toNat + 1) (f - shiftStride * (n.toNat + 1)) n i (s.push v) v
    (by simp [size]) target (by omega)
  refine ⟨step.1, by rw [step.2.1]; simp, ?_⟩
  intro a
  rw [step.2.2, size, push_slot]

abbrev InsertResume := UInt64 → UInt64 → UInt64 → Words → UInt64 → Unit × Words
abbrev insertStride : Nat := 7

def insertRun (stop : ShiftResume) (done : InsertResume) : Nat → InsertResume
  | 0 => done
  | k + 1 => fun n =>
    let push := «open_$block_set_insert_2» (shiftRun stop (n.toNat + 1))
    let next := «open_$block_set_insert_12» («open_$block_set_insert_13» (insertRun stop done k))
    let compare := «open_$block_set_insert_8»
      («open_$block_set_insert_9» («open_$block_set_insert_11» push) next)
    let read := «open_$block_set_insert_4»
      («open_$block_set_insert_5» «open_$block_set_insert_7» compare)
    «open_$block_set_insert_1» («open_$block_set_insert_3» push) read n

theorem insert_keys (stop : ShiftResume) (done : InsertResume) (f r : Nat)
    (n i : UInt64) (s : Words) (v : UInt64) (size : n.toNat = s.size)
    (target : i.toNat ≤ n.toNat) (enough : i.toNat < r) (reserve : shiftStride * (n.toNat + 1) ≤ f) :
    let run := insertRun stop done r n i 0 s v
    «$block_set_insert_1$fuel» (f + insertStride * r) n i 0 s v = some run ∧ Inserted s v run := by
  induction r generalizing i with
  | zero => omega
  | succ r ih =>
    rw [Nat.mul_succ, ← Nat.add_assoc, insertRun]
    simp only [«open_$block_set_insert_1», «open_$block_set_insert_3», «open_$block_set_insert_2»,
      «open_$block_set_insert_4», «open_$block_set_insert_5», «open_$block_set_insert_7»,
      «open_$block_set_insert_8», «open_$block_set_insert_9», «open_$block_set_insert_11»,
      «open_$block_set_insert_12», «open_$block_set_insert_13», Id.run, pure,
      «$block_set_insert_1$fuel», «$block_set_insert_3$fuel», «$block_set_insert_2$fuel»,
      «$block_set_insert_4$fuel», «$block_set_insert_5$fuel», «$block_set_insert_7$fuel»,
      «$block_set_insert_8$fuel», «$block_set_insert_9$fuel», «$block_set_insert_11$fuel»,
      «$block_set_insert_12$fuel», «$block_set_insert_13$fuel», decide_eq_true_eq, beq_iff_eq]
    split
    · apply insert_shift stop _ _ _ _ _ size target
      omega
    · rename_i more
      rw [UInt64.le_iff_toNat_le, UInt64.toNat_zero] at more
      obtain ⟨prior, read⟩ := previous_key (k := i) (s := s) (by omega) (by omega)
      split
      · rename_i existing
        have mem : v ∈ s := Array.mem_iff_getElem?.mpr ⟨_, by rwa [existing] at read⟩
        refine ⟨rfl, by simp, ?_⟩
        intro a
        exact ⟨Or.inr, by rintro (rfl | h) <;> assumption⟩
      · split
        · apply insert_shift stop _ _ _ _ _ size target
          omega
        · exact ih (i - 1) (by omega) (by omega)

def insertOnce (stop : ShiftResume) (done : InsertResume) (s : Words) (base v : UInt64) :=
  open_set_insert («open_$block_set_insert_0» (insertRun stop done (s.size + 1))) s base v

abbrev insertEntry : Nat := 2
def insertReserve := shiftStride * 2^64 + insertStride * 2^64 + insertEntry

theorem emitted_insert (stop : ShiftResume) (done : InsertResume) (f : Nat) (s : Words)
    (v : UInt64) (fits : s.size < 2^64) (enough : insertReserve ≤ f) :
    «set_insert$fuel» f s 0 v = some (insertOnce stop done s 0 v) ∧
      Inserted s v (insertOnce stop done s 0 v) := by
  have size : s.size.toUInt64.toNat = s.size := by
    simpa [Nat.toUInt64_eq] using Nat.mod_eq_of_lt fits
  let spare := f - (insertStride * (s.size + 1) + insertEntry)
  unfold insertReserve insertStride shiftStride at enough
  have cost : f = spare + insertStride * (s.size + 1) + insertEntry := by
    unfold spare insertStride
    omega
  rw [cost]
  exact insert_keys stop done spare (s.size + 1) s.size.toUInt64 s.size.toUInt64 s v
    size (Nat.le_refl _) (by omega) (by unfold shiftStride spare insertStride; omega)

abbrev KeyResume := UInt64 → UInt64 → UInt64 → Words → Words → Unit × Words
abbrev keyStride : Nat := 3
abbrev keyExit : Nat := 2

def keyRun (stop : ShiftResume) (done : InsertResume) (endKeys : KeyResume) : Nat → KeyResume
  | 0 => endKeys
  | r + 1 =>
    let next := «open_$block_collect_keys_4» (keyRun stop done endKeys r)
    let read := «open_$block_collect_keys_2» (insertOnce stop done) next
    «open_$block_collect_keys_1» read «open_$block_collect_keys_3»

theorem key_loop (stop : ShiftResume) (done : InsertResume) (endKeys : KeyResume)
    (f r : Nat) (i n pos : UInt64) (reqs s : Words)
    (room : i.toNat + r = n.toNat) (fits : s.size + r < 2^64) (enough : insertReserve ≤ f) :
    let run := keyRun stop done endKeys (r + 1) i n pos reqs s
    «$block_collect_keys_1$fuel» (f + keyExit + keyStride * r) i n pos reqs s = some run ∧
    run.2.size ≤ s.size + r ∧
    ∀ a, a ∈ run.2 ↔ a ∈ s ∨ a ∈ (offsets reqs pos r).map (sq reqs) := by
  induction r generalizing i pos s with
  | zero =>
    have last : ¬ i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    simp only [keyRun, «open_$block_collect_keys_1», «open_$block_collect_keys_3»,
      «$block_collect_keys_1$fuel», «$block_collect_keys_3$fuel», Id.run, pure,
      Nat.add_zero, last, decide_false, Bool.false_eq_true, ↓reduceIte]
    simp [offsets]
  | succ r ih =>
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have inserted := emitted_insert stop done (f + keyExit + keyStride * r + 1) s (sq reqs pos)
      (by omega) (by omega)
    have bound := inserted.2.1
    have tail := ih (i + 1) (next_record reqs pos) (insertOnce stop done s 0 (sq reqs pos)).2
      (by rw [index_next more]; omega) (by omega)
    rw [Nat.mul_succ, ← Nat.add_assoc, keyRun]
    simp only [«open_$block_collect_keys_1», «open_$block_collect_keys_2», «open_$block_collect_keys_4»,
      «$block_collect_keys_1$fuel», «$block_collect_keys_2$fuel», «$block_collect_keys_4$fuel»,
      Id.run, pure, more, decide_true, ↓reduceIte, UInt64.add_zero, inserted.1,
      Option.bind_eq_bind, Option.bind_some]
    refine ⟨tail.1, Nat.le_trans tail.2.1 (by omega), ?_⟩
    intro a
    rw [tail.2.2, inserted.2.2]
    simp only [offsets, List.map_cons, List.mem_cons]
    simp only [or_assoc, or_comm]

abbrev keyEntry : Nat := 2
def keyFuel (reqs : Words) :=
  insertReserve + keyExit + keyStride * (sq reqs countField).toNat + keyEntry

def collectKeys (stop : ShiftResume) (done : InsertResume) (endKeys : KeyResume)
    (reqs s : Words) :=
  open_collect_keys («open_$block_collect_keys_0»
    (keyRun stop done endKeys ((sq reqs countField).toNat + 1))) reqs s

theorem emitted_keys (stop : ShiftResume) (done : InsertResume) (endKeys : KeyResume)
    (reqs s : Words) (keys : List UInt64) (count : (sq reqs countField).toNat = keys.length)
    (encoded : PackedRecords reqs firstRecord.toNat keys) (size : reqs.size < 2^64) :
    let run := collectKeys stop done endKeys reqs s
    «collect_keys$fuel» (keyFuel reqs) reqs s = some run ∧
      run.2.size < 2^64 ∧ ∀ a, a ∈ run.2.toList ↔ a ∈ keys := by
  let n := sq reqs countField
  have fits := UInt64.toNat_lt n
  have loop := key_loop stop done endKeys insertReserve n.toNat 0 n firstRecord reqs #[]
    (by simp) (by simpa) (Nat.le_refl _)
  refine ⟨loop.1, Nat.lt_of_le_of_lt loop.2.1 (by simpa), ?_⟩
  have packed := packed_offsets encoded size
  rw [show firstRecord.toNat.toUInt64 = firstRecord from rfl, ← count] at packed
  intro a
  change a ∈ (keyRun stop done endKeys (n.toNat + 1) 0 n firstRecord reqs #[]).2.toList ↔ _
  simpa [n, packed] using loop.2.2 a

-- Compose the three emitted calls made after a successful graph lookup.
-- No external ordering or completeness assumption about the keys remains.
theorem collected_dispatch {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow}
    (tab : ExpansionTable x rows) (done : OriginResume) (stop : RecordResume)
    (policy : PolicyResume) (search : SearchResume) (sort : OrderResume)
    (shift : ShiftResume) (insert : InsertResume) (endKeys : KeyResume)
    (n op row : UInt64) (c d s scratch o reqs : Words)
    (origins keys : List UInt64) (room : origins.length = n.toNat)
    (read : ∀ k id, origins[k]? = some id → x[row.toNat + firstOrigin.toNat + k]? = some id)
    (count : (sq reqs countField).toNat = keys.length)
    (encoded : PackedRecords reqs firstRecord.toNat keys) (size : reqs.size < 2^64)
    (valid : ∀ id ∈ origins, ∀ a ∈ keys, Recorded t x rows id a) :
    let sorted := collectKeys shift insert endKeys reqs s
    let order := ordered search sort reqs sorted.2 scratch
    let run := dispatch done stop policy x reqs order.2 op row n c d o
    «collect_keys$fuel» (keyFuel reqs) reqs s = some sorted ∧
    «record_order$fuel» (orderFuel reqs sorted.2) reqs sorted.2 scratch = some order ∧
    «dispatch_requirements$fuel» (dispatchFuel x order.2 n) x reqs order.2 op row n c d o = some run ∧
    (run.2.2.2 = o ↔ ∀ id ∈ origins, ∀ a ∈ keys, t.permits id a) := by
  let sorted := (collectKeys shift insert endKeys reqs s).2
  have gathered := emitted_keys shift insert endKeys reqs s keys count encoded size
  have order := (emitted_order search sort 0 reqs sorted scratch gathered.2.1).1
  rw [Nat.zero_add] at order
  exact ⟨gathered.1, order, dispatch_authorities tab done stop policy search sort
    n op row c d sorted scratch o reqs gathered.2.1 origins keys room read count encoded size
    (fun a h => (gathered.2.2 a).mpr h) valid⟩

-- These constants come directly from the Rust host declarations used by
-- gate_words, push_grants, GraphTable::decode and check_authority.
open ForgeHost

theorem host_fields :
    countField.toNat = REQ_COUNT ∧ firstRecord.toNat = REQ_RECORDS ∧
    authBase.toNat = GATE_AUTH_BASE ∧ Directory.macroPolicy.header.toNat = GATE_POLICY_BASE ∧
    Directory.callerCeiling.header.toNat = GATE_CEILING_BASE ∧ chainCount.toNat = GATE_EXPANSIONS ∧
    chainBase.toNat = GATE_EXPANSION_BASE ∧ witnessWidth = PATH_STEP_WORDS := by decide

theorem host_tags :
    exactGrant = GRANT_EXACT ∧ anyArguments = GRANT_ANY_ARGUMENTS ∧ absentRow = GATE_NONE ∧
    missingPolicyTag = REC_MISSING_POLICY ∧ missingCeilingTag = REC_MISSING_CEILING ∧
    stampTag = REC_STAMP ∧ deniedBy .macroPolicy = DENIAL_MACRO_EMITS ∧
    deniedBy .callerCeiling ≠ DENIAL_MACRO_EMITS := by decide

theorem denial_words (stop : DenialCopy) (k : Nat) (i n : UInt64) (d o : Words)
    (tail : List UInt64) (room : i.toNat + tail.length = n.toNat) (enough : tail.length < k)
    (read : ∀ j w, tail[j]? = some w → d[i.toNat + j]? = some w) :
    (copyDenials stop k i n d o).2.2.toList = o.toList ++ tail := by
  induction tail generalizing k i o with
  | nil =>
    cases k with
    | zero => omega
    | succ k =>
      have done : ¬ i < n := by simp [UInt64.lt_iff_toNat_lt, ← room]
      simp only [copyDenials, «open_$block_check_requirement_28», «open_$block_check_requirement_30»,
        Id.run, pure, done, decide_false, Bool.false_eq_true, ↓reduceIte, List.append_nil]
  | cons w tail ih =>
    cases k with
    | zero => omega
    | succ k =>
      simp only [List.length_cons] at room enough
      have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
      have head : sq d i = w := word_present (by simpa using read 0 w (by simp))
      have next := ih k (i + 1) (o.push w) (by rw [index_next more]; omega) (by omega) (by
        intro j a h
        rw [index_next more, show i.toNat + 1 + j = i.toNat + (j + 1) by omega]
        exact read _ a (by simpa))
      rw [copyDenials]
      simp only [«open_$block_check_requirement_28», «open_$block_check_requirement_29»,
        «open_$block_check_requirement_31», Id.run, pure, more, decide_true, ↓reduceIte, head]
      simp [next]

theorem denial_payload (d o : Words) (fits : d.size < 2^64) :
    (finishDenials 0 d.size.toUInt64 d o).2.2.toList = o.toList ++ d.toList := by
  unfold finishDenials
  apply denial_words
  · simp [Nat.toUInt64_eq, Nat.mod_eq_of_lt fits]
  · simp [Nat.toUInt64_eq, Nat.mod_eq_of_lt fits]
  · simp

theorem witness_words (stop : WitnessCopy) (k : Nat) (i n first : UInt64) (d o reqs : Words)
    (tail : List UInt64) (room : i.toNat + tail.length = n.toNat) (enough : tail.length < k)
    (fits : d.size < 2^64) (input : reqs.size ≤ 2^64)
    (read : ∀ j w, tail[j]? = some w → reqs[first.toNat + (i.toNat + j)]? = some w) :
    (copyWitness stop k i n first d o reqs).2.2.toList =
      o.toList ++ tail ++ [d.size.toUInt64 / denialWords.toUInt64] ++ d.toList := by
  induction tail generalizing k i o with
  | nil =>
    cases k with
    | zero => omega
    | succ k =>
      have done : ¬ i < n := by simp [UInt64.lt_iff_toNat_lt, ← room]
      simp only [copyWitness, «open_$block_check_requirement_24», «open_$block_check_requirement_26»,
        Id.run, pure, done, decide_false, Bool.false_eq_true, ↓reduceIte, List.append_nil]
      rw [denial_payload _ _ fits]
      simp [denialWords]
  | cons w tail ih =>
    cases k with
    | zero => omega
    | succ k =>
      simp only [List.length_cons] at room enough
      have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
      have head : sq reqs (first + i) = w := by
        have present := read 0 w (by simp)
        rw [Nat.add_zero] at present
        have bound := (Array.getElem?_eq_some_iff.mp present).choose
        apply word_present
        rwa [UInt64.toNat_add, Nat.mod_eq_of_lt (by omega)]
      have next := ih k (i + 1) (o.push w) (by rw [index_next more]; omega) (by omega) (by
        intro j a h
        rw [index_next more, show i.toNat + 1 + j = i.toNat + (j + 1) by omega]
        exact read _ a (by simpa))
      rw [copyWitness]
      simp only [«open_$block_check_requirement_24», «open_$block_check_requirement_25»,
        «open_$block_check_requirement_27», Id.run, pure, more, decide_true, ↓reduceIte, head]
      simp [next]

structure WitnessRecord (reqs : Words) (pos a steps : UInt64) (path : List UInt64) : Prop where
  input : reqs.size < 2^64
  bound : pos.toNat + recordHeader + path.length ≤ reqs.size
  authority : reqs[pos.toNat]? = some a
  count : reqs[pos.toNat + 1]? = some steps
  length : path.length = steps.toNat * PATH_STEP_WORDS
  read : ∀ j w, path[j]? = some w → reqs[pos.toNat + recordHeader + j]? = some w

theorem witness_payload {reqs : Words} {pos a steps : UInt64} {path : List UInt64}
    (record : WitnessRecord reqs pos a steps path) (d o : Words) (fits : d.size < 2^64) :
    (finishWitness 0 (steps * witnessWidth.toUInt64) (pos + recordHeader.toUInt64) d o reqs).2.2.toList =
      o.toList ++ path ++ [d.size.toUInt64 / denialWords.toUInt64] ++ d.toList := by
  have bound := record.bound
  have input := record.input
  have length := record.length
  have width : witnessWidth.toUInt64.toNat = PATH_STEP_WORDS := rfl
  have header : recordHeader.toUInt64.toNat = recordHeader := rfl
  have size : (steps * witnessWidth.toUInt64).toNat = path.length := by
    rw [UInt64.toNat_mul, width, ← length, Nat.mod_eq_of_lt (by omega)]
  unfold finishWitness
  apply witness_words _ _ _ _ _ _ _ _ _ _ _ fits (Nat.le_of_lt input)
  · rw [UInt64.toNat_add, header, Nat.mod_eq_of_lt (by omega), UInt64.toNat_zero]
    simpa using record.read
  · simp [size]
  · simp [size]

def rejectionWords (op origin a steps : UInt64) (path : List UInt64) (d : Words) : List UInt64 :=
  [REC_EXCEEDS, op, origin, a, steps] ++ path ++ [(d.size / denialWords).toUInt64] ++ d.toList

theorem rejection_payload {reqs : Words} {pos a steps : UInt64} {path : List UInt64}
    (record : WitnessRecord reqs pos a steps path) (op origin : UInt64) (d o : Words)
    (fits : d.size < 2^64) (denied : d ≠ #[]) :
    (decisionReport (sq reqs pos) pos d op origin o reqs).2.2.toList =
      o.toList ++ rejectionWords op origin a steps path d := by
  have bound := record.bound
  have input := record.input
  have authority : sq reqs pos = a := word_present record.authority
  have count : sq reqs (pos + 1) = steps := by
    apply word_present
    unfold recordHeader at bound
    rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
    exact record.count
  have size : d.size.toUInt64.toNat = d.size := by
    simpa [Nat.toUInt64_eq] using Nat.mod_eq_of_lt fits
  have nonzero : d.size.toUInt64 ≠ 0 := by
    intro zero
    rw [zero, UInt64.toNat_zero] at size
    exact denied (Array.size_eq_zero_iff.mp size.symm)
  have amount : d.size.toUInt64 / denialWords.toUInt64 = (d.size / denialWords).toUInt64 := by
    apply UInt64.toNat_inj.mp
    rw [UInt64.toNat_div, size, show denialWords.toUInt64.toNat = denialWords from rfl,
      Nat.toUInt64_eq, UInt64.toNat_ofNat', Nat.mod_eq_of_lt (by unfold denialWords; omega)]
  simp only [decisionReport, «open_$block_check_requirement_13»,
    «open_$block_check_requirement_21», «open_$block_check_requirement_22», Id.run, pure,
    beq_iff_eq, nonzero, ↓reduceIte, count, authority]
  erw [witness_payload record _ _ fits, amount]
  simp [rejectionWords, REC_EXCEEDS]

def deniedPair (x : Words) (dir : Directory) (id a : UInt64) : List (UInt64 × UInt64) :=
  if checked x dir id a then []
  else [(deniedBy dir, expansion x id dir.field.offset)]

def denialPairs (x : Words) (a root : UInt64) (path : List UInt64) :=
  path.flatMap (fun p => deniedPair x .macroPolicy p a) ++ deniedPair x .callerCeiling root a

def pairWords (pairs : List (UInt64 × UInt64)) : List UInt64 :=
  pairs.flatMap fun p => [p.1, p.2]

theorem pair_count (pairs : List (UInt64 × UInt64)) :
    (pairWords pairs).length = denialWords * pairs.length := by
  induction pairs with
  | nil => simp [pairWords]
  | cons p tail ih =>
    simp only [pairWords, List.flatMap_cons, List.length_append, List.length_cons, List.length_nil] at *
    unfold denialWords at *
    omega

theorem pair_bound (x : Words) (a root : UInt64) (path : List UInt64) :
    (denialPairs x a root path).length ≤ path.length + 1 := by
  induction path with
  | nil =>
    simp only [denialPairs, List.flatMap_nil, List.nil_append, List.length_nil]
    unfold deniedPair
    split <;> simp
  | cons p rest ih =>
    have bound : (deniedPair x .macroPolicy p a).length ≤ 1 := by
      unfold deniedPair
      split <;> simp
    simp only [denialPairs, List.flatMap_cons, List.length_append, List.length_cons] at *
    omega

theorem pair_record (x : Words) (dir : Directory) (id a : UInt64) (d : Words) :
    (recordDenial x dir id a d).toList = d.toList ++ pairWords (deniedPair x dir id a) := by
  unfold recordDenial deniedPair
  split <;> simp [pairWords]

theorem pair_denied {x : Words} {rows : Array ExpansionRow} {id a effect : UInt64}
    {dir : Directory} {entries : Grants} (tab : ExpansionTable x rows)
    (loc : Located x rows id a effect dir entries) :
    deniedPair x dir id a = [] ↔ matchesAuthority entries a effect := by
  rw [← checked_location tab loc]
  unfold deniedPair
  split <;> simp_all

theorem policy_pairs (x : Words) (exhausted : PolicyResume)
    (i n a pos op origin : UInt64) (c d o reqs : Words) (real : 0 < c.size.toUInt64)
    (path : List UInt64) (room : i.toNat + path.length = n.toNat)
    (read : ∀ j id, path[j]? = some id → c[i.toNat + j]? = some id) :
    let denials := (d.toList ++ pairWords (denialPairs x a (sq c 0) path)).toArray
    policyRun exhausted (path.length + 1) i n a pos c d op origin o reqs x =
      decisionReport a pos denials op origin o reqs := by
  induction path generalizing i d with
  | nil =>
    have done : ¬ i < n := by simp [UInt64.lt_iff_toNat_lt, ← room]
    simp only [List.length_nil, policyRun, checkBlock, «open_$block_check_requirement_1»,
      Id.run, pure, done, decide_false, Bool.false_eq_true, ↓reduceIte]
    rw [executable_root _ _ _ _ _ _ _ _ _ real]
    simp [denialPairs, ← pair_record]
  | cons id rest ih =>
    simp only [List.length_cons] at room ⊢
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have head : sq c i = id := word_present (by simpa using read 0 id (by simp))
    rw [policyRun, executable_step _ _ _ _ _ _ _ _ _ _ _ _ more, head]
    rw [ih (i + 1) _ (by rw [index_next more]; omega) (by
      intro j r h
      rw [index_next more, show i.toNat + 1 + j = i.toNat + (j + 1) by omega]
      exact read (j + 1) r (by simpa))]
    simp [pair_record, pairWords, denialPairs]

def hostRejection (op origin a steps : UInt64) (path : List UInt64)
    (pairs : List (UInt64 × UInt64)) : List UInt64 :=
  if pairs = [] then []
  else [REC_EXCEEDS, op, origin, a, steps] ++ path ++ [pairs.length.toUInt64] ++ pairWords pairs

theorem emitted_rejection {reqs : Words} {pos a steps : UInt64} {path : List UInt64}
    (record : WitnessRecord reqs pos a steps path) (op origin : UInt64)
    (x c d o : Words) (exhausted : PolicyResume) (positive : 0 < c.size)
    (capacity : denialWords * (c.size + 1) < 2^64) :
    let run := runRequirement exhausted x reqs pos op origin c d o
    let pairs := denialPairs x a (sq c 0) c.toList
    «check_requirement$fuel» checkReserve x reqs pos op origin c d o = some run ∧
      run.2.2.toList = o.toList ++ hostRejection op origin a steps path pairs := by
  have fits : c.size < 2^64 := by unfold denialWords at capacity; omega
  have count : c.size.toUInt64.toNat = c.size := by
    simpa [Nat.toUInt64_eq] using Nat.mod_eq_of_lt fits
  have real : 0 < c.size.toUInt64 := by
    rw [UInt64.lt_iff_toNat_lt, UInt64.toNat_zero, count]; exact positive
  have same : sq reqs pos = a := word_present record.authority
  refine ⟨requirement_fuel checkReserve x exhausted pos op origin c d o reqs positive fits
    (Nat.le_refl _), ?_⟩
  have report := policy_pairs x exhausted 0 c.size.toUInt64 (sq reqs pos) pos op origin c #[] o reqs
    real c.toList (by simp [count]) (by simp)
  simp only [Array.length_toList, List.nil_append] at report
  simp only [runRequirement, open_check_requirement, «open_$block_check_requirement_0», UInt64.add_zero,
    Id.run, pure]
  erw [report]
  let pairs := denialPairs x a (sq c 0) c.toList
  have length : (pairWords pairs).toArray.size = denialWords * pairs.length := by simp [pair_count]
  have bound : (pairWords pairs).toArray.size < 2^64 := by
    rw [length]
    have limit : pairs.length ≤ c.size + 1 := by simpa [pairs] using pair_bound x a (sq c 0) c.toList
    exact Nat.lt_of_le_of_lt (Nat.mul_le_mul_left _ limit) capacity
  rw [same]
  by_cases empty : pairs = []
  · change (decisionReport _ _ (pairWords pairs).toArray _ _ _ _).2.2.toList =
      _ ++ hostRejection _ _ _ _ _ pairs
    rw [empty]
    simp only [hostRejection, ↓reduceIte, List.append_nil]
    exact congrArg (fun r : Report => r.2.2.toList)
      ((decision_clean a pos op origin #[] o reqs).mpr rfl)
  · have nonzero : (pairWords pairs).toArray ≠ #[] := by
      intro zero
      have nonempty : 0 < pairs.length := by
        cases h : pairs with
        | nil => exact (empty h).elim
        | cons => simp
      rw [zero, Array.size_empty] at length
      unfold denialWords at length
      omega
    have payload := rejection_payload record op origin (pairWords pairs).toArray o bound nonzero
    rw [same] at payload
    have amount : (pairWords pairs).toArray.size / denialWords = pairs.length := by
      rw [length]
      unfold denialWords
      omega
    rw [payload]
    change _ = o.toList ++ hostRejection op origin a steps path pairs
    simp only [rejectionWords, amount, hostRejection, empty, ↓reduceIte]

open ForgeHost

abbrev OpResult := Unit × Scratch × Words
abbrev AuditResume := UInt64 → UInt64 → Words → Scratch → OpResult
abbrev GateResume := UInt64 → UInt64 → Scratch → Words → UInt64 → GraphIdx → Words → Words → Words
abbrev GraphLookup := Words → GraphIdx → Bfs → UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → Words × Bfs

-- Explicit exhaustion continuations for every loop. None are constrained
-- by the result statements.
structure GateStops where
  shift : ShiftResume
  insert : InsertResume
  keys : KeyResume
  search : SearchResume
  order : OrderResume
  policy : PolicyResume
  records : RecordResume
  origins : OriginResume
  audit : AuditResume
  stamps : StampResume
  gate : GateResume

structure GraphCalls where
  index : Words → GraphIdx
  requirements : GraphLookup

def runAudit (stop : AuditResume) : Nat → AuditResume
  | 0 => stop
  | r + 1 =>
    let next := «open_$block_operation_10» («open_$block_operation_12» (runAudit stop r))
    «open_$block_operation_9» next «open_$block_operation_11»

abbrev auditStride : Nat := 3
abbrev auditExit : Nat := 2

theorem audit_loop (stop : AuditResume) (spare : Nat) (i n : UInt64) (g o : Words) (s : Scratch)
    (keys : List UInt64) (room : i.toNat + keys.length = n.toNat)
    (read : ∀ k a, keys[k]? = some a → s.sorted[i.toNat + k]? = some a) :
    let result := ((), s, o ++ keys.toArray)
    runAudit stop (keys.length + 1) i n o s = result ∧
    «$block_operation_9$fuel» (spare + auditExit + auditStride * keys.length) i n g o s =
      some result := by
  induction keys generalizing i o with
  | nil =>
    have last : ¬ i < n := by simp [UInt64.lt_iff_toNat_lt, ← room]
    simp only [List.length_nil, runAudit, «open_$block_operation_9», «open_$block_operation_11»,
      «$block_operation_9$fuel», «$block_operation_11$fuel», Id.run, pure, Nat.mul_zero,
      Nat.add_zero, last, decide_false, Bool.false_eq_true, ↓reduceIte]
    simp
  | cons a rest ih =>
    simp only [List.length_cons] at room ⊢
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have head : sq s.sorted i = a := word_present (by simpa using read 0 a (by simp))
    have tail := ih (i + 1) (o.push a) (by rw [index_next more]; omega) (by
      intro j v h
      rw [index_next more, show i.toNat + 1 + j = i.toNat + (j + 1) by omega]
      exact read (j + 1) v (by simpa))
    rw [Nat.mul_succ, ← Nat.add_assoc, runAudit]
    simp only [«open_$block_operation_9», «open_$block_operation_10», «open_$block_operation_12»,
      «$block_operation_9$fuel», «$block_operation_10$fuel», «$block_operation_12$fuel»,
      Id.run, pure, more, decide_true, ↓reduceIte, head]
    simp [tail.1, tail.2]

def auditRecords (z : GateStops) : AuditResume :=
  fun i n out s => runAudit z.audit (s.sorted.size + 1) i n out s

def checkRecords (z : GateStops) :=
  «open_$block_operation_7» (collectKeys z.shift z.insert z.keys) (ordered z.search z.order)
    (dispatch z.origins z.records z.policy) (auditRecords z)

def runOperation (z : GateStops) (graph : GraphCalls) :=
  let branch := «open_$block_operation_3» graph.requirements «open_$block_operation_5»
    («open_$block_operation_6» (checkRecords z))
  open_operation («open_$block_operation_0» «open_$block_operation_1» («open_$block_operation_2» branch))

def originCount : UInt64 := 5
def opKind : UInt64 := 0
def opA : UInt64 := 1
def opB : UInt64 := 2
def opC : UInt64 := 3
def opD : UInt64 := 4

def graphAnswer (graph : GraphCalls) (g : Words) (gi : GraphIdx) (x : Words)
    (row : UInt64) (s : Scratch) : Words × Bfs :=
  graph.requirements g gi s.bfs (wd x (row + opKind)) (wd x (row + opA))
    (wd x (row + opB)) (wd x (row + opC)) (wd x (row + opD))

def operationAnswer (z : GateStops) (x reqs : Words) (op row : UInt64) (s : Scratch) (o : Words) :=
  if sq reqs REQ_CODE.toUInt64 = REQ_OK then
    checkRecords z reqs (wd x (row + originCount)) op o row s x
  else ((), s, (((o.push REC_FAULT).push op).push reqs.size.toUInt64) ++ reqs)

theorem operation_branch (z : GateStops) (graph : GraphCalls) (g : Words) (gi : GraphIdx)
    (x : Words) (op row : UInt64) (s : Scratch) (o : Words) :
    runOperation z graph g gi x op row s o =
      if wd x (row + originCount) = 0 then ((), s, (o.push REC_SOURCE).push op)
      else
        let answer := graphAnswer graph g gi x row s
        operationAnswer z x answer.1 op row {s with bfs := answer.2} o := by
  simp only [runOperation, open_operation, «open_$block_operation_0», «open_$block_operation_1»,
    «open_$block_operation_2», «open_$block_operation_3», «open_$block_operation_5»,
    «open_$block_operation_6», Id.run, pure, originCount, graphAnswer, opKind, opA, opB,
    opC, opD, operationAnswer, REC_SOURCE, REC_FAULT, REQ_CODE, REQ_OK, show (0:Nat).toUInt64 = 0 from rfl,
    beq_iff_eq, bne_iff_ne]
  simp [ite_not]

def auditHeader (o : Words) (op : UInt64) (keys : Words) :=
  ((o.push REC_AUDIT).push op).push keys.size.toUInt64

def afterCheck (z : GateStops) (x reqs : Words) (op row : UInt64) (s : Scratch) (o : Words) :
    Scratch × Words :=
  let keys := (collectKeys z.shift z.insert z.keys reqs s.sorted).2
  let order := (ordered z.search z.order reqs keys s.order).2
  let checked := dispatch z.origins z.records z.policy x reqs order op row (wd x (row + originCount))
    s.ancestors s.denials o
  ({s with sorted := keys, order := order, ancestors := checked.2.1, denials := checked.2.2.1}, checked.2.2.2)

theorem audited_check (z : GateStops) (x reqs : Words) (op row : UInt64) (s : Scratch) (o : Words)
    (fits : (afterCheck z x reqs op row s o).1.sorted.size < 2^64) :
    let result := afterCheck z x reqs op row s o
    checkRecords z reqs (wd x (row + originCount)) op o row s x =
      ((), result.1, auditHeader result.2 op result.1.sorted ++ result.1.sorted) := by
  let result := afterCheck z x reqs op row s o
  have step := (audit_loop z.audit 0 0 result.1.sorted.size.toUInt64 #[]
    (auditHeader result.2 op result.1.sorted) result.1 result.1.sorted.toList
    (by simpa [Nat.toUInt64_eq] using (Nat.mod_eq_of_lt fits).symm) (by simp)).1
  rw [Array.length_toList, Array.toArray_toList] at step
  exact step

structure GateInput (t : AuthorityTable) (x : Words) (rows : Array ExpansionRow)
    (row : UInt64) (reqs : Words) where
  origins : List UInt64
  keys : List UInt64
  room : origins.length = (wd x (row + originCount)).toNat
  read : ∀ k id, origins[k]? = some id → x[row.toNat + firstOrigin.toNat + k]? = some id
  count : (sq reqs countField).toNat = keys.length
  encoded : PackedRecords reqs firstRecord.toNat keys
  size : reqs.size < 2^64
  valid : ∀ id ∈ origins, ∀ a ∈ keys, Recorded t x rows id a

def auditOnly (o : Words) (op : UInt64) (keys : Words) := auditHeader o op keys ++ keys

theorem audit_injective (before after : Words) (op : UInt64) (keys : Words) :
    auditOnly before op keys = auditOnly after op keys ↔ before = after := by
  constructor
  · intro eq
    have lists := congrArg Array.toList eq
    simp [auditOnly, auditHeader] at lists
    exact lists
  · exact fun h => h ▸ rfl

theorem operation_permission {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow}
    (tab : ExpansionTable x rows) (z : GateStops) (reqs : Words) (op row : UInt64)
    (s : Scratch) (o : Words) (input : GateInput t x rows row reqs) :
    let result := afterCheck z x reqs op row s o
    let run := checkRecords z reqs (wd x (row + originCount)) op o row s x
    (∀ a, a ∈ result.1.sorted.toList ↔ a ∈ input.keys) ∧
    run = ((), result.1, auditOnly result.2 op result.1.sorted) ∧
    (run.2.2 = auditOnly o op result.1.sorted ↔
      ∀ id ∈ input.origins, ∀ a ∈ input.keys, t.permits id a) := by
  have gathered := emitted_keys z.shift z.insert z.keys reqs s.sorted input.keys
    input.count input.encoded input.size
  have checked := collected_dispatch tab z.origins z.records z.policy z.search z.order
    z.shift z.insert z.keys (wd x (row + originCount)) op row s.ancestors s.denials s.sorted
    s.order o reqs input.origins input.keys input.room input.read input.count input.encoded
    input.size input.valid
  have run := audited_check z x reqs op row s o gathered.2.1
  refine ⟨gathered.2.2, run, ?_⟩
  rw [run]
  exact (audit_injective _ _ _ _).trans checked.2.2.2

def initialScratch : Scratch :=
  ⟨bfs_new, #[], #[], #[], #[]⟩

def gateRun (z : GateStops) (graph : GraphCalls) : Nat → GateResume
  | 0 => z.gate
  | k + 1 =>
    let next := «open_$block_gate_4» (gateRun z graph k)
    let call := «open_$block_gate_2» (runOperation z graph) next
    «open_$block_gate_1» call «open_$block_gate_3»

def runGate (z : GateStops) (graph : GraphCalls) (g x : Words) : Words :=
  let loop := gateRun z graph ((wd x GATE_OPS.toUInt64).toNat + 1)
  let body := «open_$block_gate_0» (runStamps z.stamps) graph.index loop
  open_fg_gate («open_$block_fg_gate_0» (open_gate body)) g x

def walkOperations (z : GateStops) (graph : GraphCalls) (g x : Words) :
    List UInt64 → UInt64 → Scratch → Words → Words
  | [], _, _, o => o
  | row :: rest, i, s, o =>
    let result := runOperation z graph g (graph.index g) x i row s o
    walkOperations z graph g x rest (i + 1) result.2.1 result.2.2

theorem operation_loop (z : GateStops) (graph : GraphCalls) (g x : Words)
    (i n base : UInt64) (s : Scratch) (o : Words) (ops : List UInt64)
    (count : i.toNat + ops.length = n.toNat) (fits : x.size ≤ 2^64)
    (read : ∀ j row, ops[j]? = some row → x[base.toNat + (i.toNat + j)]? = some row) :
    gateRun z graph (ops.length + 1) i n s o base (graph.index g) g x =
      walkOperations z graph g x ops i s o := by
  induction ops generalizing i s o with
  | nil =>
    have last : ¬ i < n := by simp [UInt64.lt_iff_toNat_lt, ← count]
    simp only [List.length_nil, gateRun, «open_$block_gate_1», «open_$block_gate_3»,
      Id.run, pure, last, decide_false, Bool.false_eq_true, ↓reduceIte, walkOperations]
  | cons row rest ih =>
    simp only [List.length_cons] at count ⊢
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have head : wd x (base + i) = row := by
      have present := read 0 row (by simp)
      rw [Nat.add_zero] at present
      have bound := (Array.getElem?_eq_some_iff.mp present).choose
      apply word_present
      rwa [UInt64.toNat_add, Nat.mod_eq_of_lt (by omega)]
    rw [gateRun, walkOperations]
    simp only [«open_$block_gate_1», «open_$block_gate_2», «open_$block_gate_4»,
      Id.run, pure, more, decide_true, ↓reduceIte, head]
    exact ih (i + 1) _ _ (by rw [index_next more]; omega) (by
      intro j r h
      rw [index_next more, show i.toNat + 1 + j = i.toNat + (j + 1) by omega]
      exact read (j + 1) r (by simpa))

structure OperationTable (x : Words) (ops : List UInt64) : Prop where
  count : (wd x GATE_OPS.toUInt64).toNat = ops.length
  read : ∀ i row, ops[i]? = some row →
    x[(wd x GATE_OP_BASE.toUInt64).toNat + i]? = some row

theorem gate_directory {x : Words} {rows : Array ExpansionRow} {ops : List UInt64}
    (tab : ExpansionTable x rows) (table : OperationTable x ops)
    (z : GateStops) (graph : GraphCalls) (g : Words) :
    runGate z graph g x = walkOperations z graph g x ops 0 initialScratch (stampRows rows.toList 0 #[]) := by
  have stamps := (emitted_stamps tab z.stamps 0 #[]).1
  have loop := operation_loop z graph g x 0 (wd x GATE_OPS.toUInt64) (wd x GATE_OP_BASE.toUInt64)
    initialScratch (stampRows rows.toList 0 #[]) ops (by simp [table.count]) tab.fits
    (by simpa using table.read)
  simp only [runGate, open_fg_gate, «open_$block_fg_gate_0», open_gate, «open_$block_gate_0»,
    Id.run, pure, table.count]
  erw [stamps]
  exact loop

-- Every operation is accounted for by a source marker, a graph fault or
-- a checked audit. In the last case the interval before the audit is
-- unchanged exactly when every origin permits all its requirements.
inductive GateTrace (t : AuthorityTable) (rows : Array ExpansionRow) (graph : GraphCalls)
    (g x : Words) : List UInt64 → UInt64 → Scratch → Words → Words → Prop where
  | done {i s o} : GateTrace t rows graph g x [] i s o o
  | source {row rest i s o out} (empty : wd x (row + originCount) = 0)
      (next : GateTrace t rows graph g x rest (i + 1) s ((o.push REC_SOURCE).push i) out) :
      GateTrace t rows graph g x (row :: rest) i s o out
  | fault {row rest i s o out reqs bfs} (generated : wd x (row + originCount) ≠ 0)
      (answer : graphAnswer graph g (graph.index g) x row s = (reqs, bfs))
      (failed : sq reqs REQ_CODE.toUInt64 ≠ REQ_OK)
      (next : GateTrace t rows graph g x rest (i + 1) {s with bfs := bfs}
        ((((o.push REC_FAULT).push i).push reqs.size.toUInt64) ++ reqs) out) :
      GateTrace t rows graph g x (row :: rest) i s o out
  | audit {row rest i s o out reqs bfs s' report} (generated : wd x (row + originCount) ≠ 0)
      (answer : graphAnswer graph g (graph.index g) x row s = (reqs, bfs))
      (success : sq reqs REQ_CODE.toUInt64 = REQ_OK)
      (input : GateInput t x rows row reqs)
      (state : s'.bfs = bfs) (keys : ∀ a, a ∈ s'.sorted.toList ↔ a ∈ input.keys)
      (decision : report = o ↔ ∀ id ∈ input.origins, ∀ a ∈ input.keys, t.permits id a)
      (next : GateTrace t rows graph g x rest (i + 1) s' (auditOnly report i s'.sorted) out) :
      GateTrace t rows graph g x (row :: rest) i s o out

def ValidResponses (t : AuthorityTable) (rows : Array ExpansionRow) (graph : GraphCalls)
    (g x : Words) (ops : List UInt64) : Prop :=
  ∀ row ∈ ops, wd x (row + originCount) ≠ 0 → ∀ s,
    let reqs := (graphAnswer graph g (graph.index g) x row s).1
    sq reqs REQ_CODE.toUInt64 = REQ_OK → Nonempty (GateInput t x rows row reqs)

theorem trace_operations {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow}
    {graph : GraphCalls} {g : Words} (tab : ExpansionTable x rows) (z : GateStops)
    (ops : List UInt64) (i : UInt64) (s : Scratch) (o : Words)
    (valid : ValidResponses t rows graph g x ops) :
    GateTrace t rows graph g x ops i s o (walkOperations z graph g x ops i s o) := by
  induction ops generalizing i s o with
  | nil => exact .done
  | cons row rest ih =>
    have tail : ValidResponses t rows graph g x rest := fun r h => valid r (by simp [h])
    rw [walkOperations, operation_branch]
    by_cases empty : wd x (row + originCount) = 0
    · rw [ite_eq_left empty]
      exact .source empty (ih _ _ _ tail)
    · rw [ite_eq_right empty]
      let answer := graphAnswer graph g (graph.index g) x row s
      by_cases ok : sq answer.1 REQ_CODE.toUInt64 = REQ_OK
      · obtain ⟨input⟩ := valid row (by simp) empty s ok
        have result := operation_permission tab z answer.1 i row {s with bfs := answer.2} o input
        unfold operationAnswer
        rw [ite_eq_left ok, result.2.1]
        rw [result.2.1] at result
        exact .audit empty rfl ok input rfl result.1
          ((audit_injective _ _ _ _).symm.trans result.2.2) (ih _ _ _ tail)
      · unfold operationAnswer
        rw [ite_eq_right ok]
        exact .fault empty rfl ok (ih _ _ _ tail)

def Sufficient {α : Type} (run : Nat → Option α) (result : α) : Prop :=
  ∃ threshold, ∀ fuel, threshold ≤ fuel → run fuel = some result

theorem keys_ready (z : GateStops) (reqs s : Words) (fuel : Nat) (enough : keyFuel reqs ≤ fuel) :
    «collect_keys$fuel» fuel reqs s = some (collectKeys z.shift z.insert z.keys reqs s) := by
  let n := sq reqs countField
  let extra := fuel - keyFuel reqs
  have cost : fuel = insertReserve + extra + keyExit + keyStride * n.toNat + keyEntry := by
    unfold extra n
    unfold keyFuel at *
    omega
  rw [cost]
  exact (key_loop z.shift z.insert z.keys (insertReserve + extra) n.toNat 0 n firstRecord reqs #[]
    (by simp) (by simpa using UInt64.toNat_lt n) (Nat.le_add_right _ _)).1

structure TraversalInput (t : AuthorityTable) (x : Words) (rows : Array ExpansionRow)
    (row : UInt64) (reqs : Words) where
  origins : List UInt64
  keys : List UInt64
  room : origins.length = (wd x (row + originCount)).toNat
  read : ∀ k id, origins[k]? = some id → x[row.toNat + firstOrigin.toNat + k]? = some id
  count : (sq reqs countField).toNat = keys.length
  encoded : PackedRecords reqs firstRecord.toNat keys
  size : reqs.size < 2^64
  valid : ∀ id ∈ origins, ∀ _ ∈ keys, Routed t rows id

def GateInput.traversal {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow}
    {row : UInt64} {reqs : Words} (input : GateInput t x rows row reqs) :
    TraversalInput t x rows row reqs :=
  ⟨input.origins, input.keys, input.room, input.read, input.count, input.encoded, input.size,
    fun id hi a ha => ⟨(input.valid id hi a ha).links, (input.valid id hi a ha).room⟩⟩

def TraversalResponses (t : AuthorityTable) (rows : Array ExpansionRow) (graph : GraphCalls)
    (g x : Words) (ops : List UInt64) : Prop :=
  ∀ row ∈ ops, wd x (row + originCount) ≠ 0 → ∀ s,
    let reqs := (graphAnswer graph g (graph.index g) x row s).1
    sq reqs REQ_CODE.toUInt64 = REQ_OK → Nonempty (TraversalInput t x rows row reqs)

theorem check_ready {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow}
    (tab : ExpansionTable x rows) (z : GateStops) (g reqs : Words) (op row : UInt64)
    (s : Scratch) (o : Words) (input : TraversalInput t x rows row reqs) :
    let n := wd x (row + originCount)
    Sufficient (fun f => «$block_operation_7$fuel» f reqs n g op o row s x)
      (checkRecords z reqs n op o row s x) := by
  let n := wd x (row + originCount)
  let keys := (collectKeys z.shift z.insert z.keys reqs s.sorted).2
  let order := (ordered z.search z.order reqs keys s.order).2
  let result := afterCheck z x reqs op row s o
  let loop := auditExit + auditStride * keys.size
  let minimum := keyFuel reqs + orderFuel reqs keys + dispatchFuel x order n + loop
  refine ⟨minimum + 1, ?_⟩
  rintro (_ | f) enough
  · omega
  have budget : minimum ≤ f := by omega
  unfold minimum at budget
  have collected := emitted_keys z.shift z.insert z.keys reqs s.sorted input.keys
    input.count input.encoded input.size
  have getKeys := keys_ready z reqs s.sorted f (by omega)
  have getOrder := (emitted_order z.search z.order (f - orderFuel reqs keys) reqs keys
    s.order collected.2.1).1
  rw [Nat.sub_add_cancel (by omega)] at getOrder
  let extra := f - dispatchFuel x order n
  have getDispatch := dispatch_ready tab z.origins z.records z.policy z.search z.order
    n op row s.ancestors s.denials keys s.order o reqs collected.2.1 input.origins input.keys
    input.room input.read input.count input.encoded input.size
    (fun a h => (collected.2.2 a).mpr h) input.valid extra
  have paid : dispatchFuel x order n extra = f := by
    have room : dispatchFuel x order n ≤ f := by omega
    unfold extra
    unfold dispatchFuel at *
    omega
  dsimp only at getDispatch
  rw [paid] at getDispatch
  have audit := (audit_loop z.audit (f - loop) 0 keys.size.toUInt64 g
    (auditHeader result.2 op keys) result.1 keys.toList
    (by simpa [Nat.toUInt64_eq] using (Nat.mod_eq_of_lt collected.2.1).symm)
    (by simp; exact fun _ _ h => h)).2
  rw [Array.length_toList, Array.toArray_toList, Nat.add_assoc,
    Nat.sub_add_cancel (show loop ≤ f by omega)] at audit
  rw [audited_check _ _ _ _ _ _ _ collected.2.1]
  simp only [«$block_operation_7$fuel», getKeys, Option.bind_eq_bind, Option.bind_some]
  erw [getOrder]
  simp only [Option.bind_some]
  erw [getDispatch]
  simp only [Option.bind_some]
  exact audit

def LookupReady (graph : GraphCalls) (g x : Words) (row : UInt64) (s : Scratch) : Prop :=
  Sufficient (fun f => «requirements_in$fuel» f g (graph.index g) s.bfs
    (wd x (row + opKind)) (wd x (row + opA)) (wd x (row + opB))
    (wd x (row + opC)) (wd x (row + opD)))
    (graphAnswer graph g (graph.index g) x row s)

-- operation, its initial block and the control blocks through the branch
-- on the graph result precede the calls that construct the audit.
abbrev operationStart : Nat := 5

theorem operation_ready {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow}
    (tab : ExpansionTable x rows) (z : GateStops) (graph : GraphCalls)
    (g : Words) (op row : UInt64) (s : Scratch) (o : Words)
    (lookup : wd x (row + originCount) ≠ 0 → LookupReady graph g x row s)
    (valid : wd x (row + originCount) ≠ 0 →
      let reqs := (graphAnswer graph g (graph.index g) x row s).1
      sq reqs REQ_CODE.toUInt64 = REQ_OK → Nonempty (TraversalInput t x rows row reqs)) :
    Sufficient (fun f => «operation$fuel» f g (graph.index g) x op row s o)
      (runOperation z graph g (graph.index g) x op row s o) := by
  rw [operation_branch]
  by_cases empty : wd x (row + originCount) = 0
  · refine ⟨operationStart, ?_⟩
    intro f enough
    rw [← Nat.sub_add_cancel enough, ite_eq_left empty]
    unfold originCount at empty
    simp only [«operation$fuel», «$block_operation_0$fuel», «$block_operation_1$fuel»,
      empty, beq_self_eq_true, ↓reduceIte, REC_SOURCE]
    rfl
  · rw [ite_eq_right empty]
    obtain ⟨cost, graphRun⟩ := lookup empty
    let result := graphAnswer graph g (graph.index g) x row s
    have ready : ∃ bound, ∀ f, bound ≤ f → sq result.1 REQ_CODE.toUInt64 = REQ_OK →
        «$block_operation_7$fuel» f result.1 (wd x (row + originCount)) g op o row
          {s with bfs := result.2} x =
        some (checkRecords z result.1 (wd x (row + originCount)) op o row {s with bfs := result.2} x) := by
      by_cases ok : sq result.1 REQ_CODE.toUInt64 = REQ_OK
      · obtain ⟨input⟩ := valid empty ok
        obtain ⟨bound, run⟩ := check_ready tab z g result.1 op row {s with bfs := result.2} o input
        exact ⟨bound, fun f h _ => run f h⟩
      · exact ⟨0, fun _ _ yes => (ok yes).elim⟩
    obtain ⟨bound, checked⟩ := ready
    refine ⟨cost + bound + operationStart, ?_⟩
    intro fuel enough
    let f := fuel - operationStart
    have total : fuel = f + operationStart := by unfold f; omega
    have ran := graphRun (f + 1) (by unfold f; omega)
    have check := checked f (by unfold f; omega)
    rw [total]
    unfold originCount at empty
    simp only [«operation$fuel», «$block_operation_0$fuel», «$block_operation_2$fuel»,
      «$block_operation_3$fuel», beq_iff_eq, empty, ↓reduceIte]
    simp only [opKind, opA, opB, opC, opD] at ran
    rw [ran]
    simp only [Option.bind_eq_bind, Option.bind_some, bne_iff_ne, operationAnswer, REQ_CODE, REQ_OK,
      show (0:Nat).toUInt64 = 0 from rfl, originCount]
    by_cases ok : sq result.1 0 = 0
    · erw [ite_eq_right (show ¬sq result.1 0 ≠ 0 from fun ne => ne ok), ite_eq_left ok]
      exact check ok
    · erw [ite_eq_left ok, ite_eq_right ok]
      rfl

abbrev gateStride : Nat := 3
abbrev gateExit : Nat := 2

theorem walk_ready {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow}
    (tab : ExpansionTable x rows) (z : GateStops) (graph : GraphCalls) (g : Words)
    (i n base : UInt64) (s : Scratch) (o : Words) (ops : List UInt64)
    (count : i.toNat + ops.length = n.toNat)
    (read : ∀ j row, ops[j]? = some row → x[base.toNat + (i.toNat + j)]? = some row)
    (lookup : ∀ row ∈ ops, wd x (row + originCount) ≠ 0 → ∀ state, LookupReady graph g x row state)
    (valid : TraversalResponses t rows graph g x ops) :
    Sufficient (fun f => «$block_gate_1$fuel» f i n s o base (graph.index g) g x)
      (walkOperations z graph g x ops i s o) := by
  induction ops generalizing i s o with
  | nil =>
    have last : ¬ i < n := by simp [UInt64.lt_iff_toNat_lt, ← count]
    refine ⟨gateExit, ?_⟩
    intro f enough
    rw [← Nat.sub_add_cancel enough]
    simp only [«$block_gate_1$fuel», «$block_gate_3$fuel», last, decide_false, Bool.false_eq_true,
      ↓reduceIte, walkOperations]
    rfl
  | cons row rest ih =>
    simp only [List.length_cons] at count
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have head : wd x (base + i) = row := by
      have present := read 0 row (by simp)
      rw [Nat.add_zero] at present
      have bound := (Array.getElem?_eq_some_iff.mp present).choose
      have fits := tab.fits
      apply word_present
      rwa [UInt64.toNat_add, Nat.mod_eq_of_lt (by omega)]
    let result := runOperation z graph g (graph.index g) x i row s o
    obtain ⟨cost, ready⟩ := operation_ready tab z graph g i row s o
      (fun h => lookup row (by simp) h s) (fun h => valid row (by simp) h s)
    obtain ⟨later, tail⟩ := ih (i + 1) result.2.1 result.2.2 (by rw [index_next more]; omega) (by
      intro j r h
      rw [index_next more, show i.toNat + 1 + j = i.toNat + (j + 1) by omega]
      exact read (j + 1) r (by simpa)) (fun r h => lookup r (by simp [h])) (fun r h => valid r (by simp [h]))
    refine ⟨cost + later + gateStride, ?_⟩
    intro fuel enough
    let f := fuel - gateStride
    have total : fuel = f + gateStride := by unfold f; omega
    have run := ready (f + 1) (by unfold f; omega)
    rw [total, walkOperations]
    simp only [«$block_gate_1$fuel», «$block_gate_2$fuel», «$block_gate_4$fuel»,
      more, decide_true, ↓reduceIte, head, run, Option.bind_eq_bind, Option.bind_some]
    exact tail f (by unfold f; omega)

abbrev gateStart : Nat := 3

theorem gate_ready {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow} {ops : List UInt64}
    (tab : ExpansionTable x rows) (table : OperationTable x ops)
    (z : GateStops) (graph : GraphCalls) (g : Words)
    (index : Sufficient (fun f => «graph_index$fuel» f g) (graph.index g))
    (lookup : ∀ row ∈ ops, wd x (row + originCount) ≠ 0 → ∀ s, LookupReady graph g x row s)
    (valid : TraversalResponses t rows graph g x ops) :
    Sufficient (fun f => «fg_gate$fuel» f g x) (runGate z graph g x) := by
  rw [gate_directory tab table]
  obtain ⟨initial, makeIndex⟩ := index
  obtain ⟨later, run⟩ := walk_ready tab z graph g 0 (wd x GATE_OPS.toUInt64)
    (wd x GATE_OP_BASE.toUInt64) initialScratch (stampRows rows.toList 0 #[]) ops
    (by simp [table.count]) (by simpa using table.read) lookup valid
  refine ⟨initial + later + stampFuel x + gateStart, ?_⟩
  intro fuel enough
  let f := fuel - gateStart
  have total : fuel = f + gateStart := by unfold f; omega
  have stamps := (emitted_stamps tab z.stamps (f - stampFuel x) #[]).2
  rw [Nat.sub_add_cancel (show stampFuel x ≤ f by unfold f; omega)] at stamps
  have gi := makeIndex f (by unfold f; omega)
  rw [total]
  simp only [«fg_gate$fuel», «gate$fuel», «$block_gate_0$fuel», gi,
    Option.bind_eq_bind, Option.bind_some]
  have body := run f (by unfold f; omega)
  dsimp only at body
  erw [stamps]
  simp only [Option.bind_some]
  erw [body]
  rfl

theorem emitted_gate {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow} {ops : List UInt64}
    (tab : ExpansionTable x rows) (table : OperationTable x ops)
    (z : GateStops) (graph : GraphCalls) (g : Words)
    (index : Sufficient (fun f => «graph_index$fuel» f g) (graph.index g))
    (lookup : ∀ row ∈ ops, wd x (row + originCount) ≠ 0 → ∀ s, LookupReady graph g x row s)
    (valid : ValidResponses t rows graph g x ops) :
    Sufficient (fun f => «fg_gate$fuel» f g x) (runGate z graph g x) ∧
    GateTrace t rows graph g x ops 0 initialScratch (stampRows rows.toList 0 #[]) (runGate z graph g x) := by
  refine ⟨gate_ready (t := t) tab table z graph g index lookup ?_, ?_⟩
  · intro row found live s _ ok
    obtain ⟨input⟩ := valid row found live s ok
    exact ⟨input.traversal⟩
  · rw [gate_directory tab table]
    exact trace_operations tab z _ _ _ _ valid

open ForgeHost

-- The graph starts with two counts. Every row starts with a package and
-- item, followed by the length of its direct requirements.
def graphStart : UInt64 := 2
def nodeCountField : UInt64 := 0
def ruleCountField : UInt64 := 1
def definitionWidth : UInt64 := 2
def callWidth : UInt64 := 3
def handlerWidth : UInt64 := 5
def unresolvedWidth : UInt64 := 2

def directEnd (g : Words) (p : UInt64) : UInt64 :=
  let start := p + definitionWidth
  start + (1 + at_s g start)

def edgeEnd (g : Words) : Nat → UInt64 → UInt64
  | 0, p => p
  | k + 1, p =>
    let tag := at_s g p
    let width := if tag = EDGE_CALL then callWidth else
      if tag = EDGE_HANDLER then handlerWidth else unresolvedWidth
    edgeEnd g k (p + width)

def addRuleIndex (gi : GraphIdx) (g : Words) (pos : UInt64) : GraphIdx :=
  { gi with
    rule_pkg := gi.rule_pkg.push (at_s g pos)
    rule_item := gi.rule_item.push (at_s g (pos + 1))
    rule_pos := gi.rule_pos.push (pos + definitionWidth) }

def addNodeIndex (gi : GraphIdx) (g : Words) (pos : UInt64) : GraphIdx :=
  { gi with
    node_pkg := gi.node_pkg.push (at_s g pos)
    node_item := gi.node_item.push (at_s g (pos + 1))
    node_pos := gi.node_pos.push (pos + definitionWidth) }

def ruleIndex (g : Words) : Nat → UInt64 → GraphIdx → GraphIdx
  | 0, _, gi => gi
  | r + 1, pos, gi => ruleIndex g r (directEnd g pos) (addRuleIndex gi g pos)

def nodeIndex (g : Words) (rules : UInt64) : Nat → UInt64 → GraphIdx → GraphIdx
  | 0, pos, gi => ruleIndex g rules.toNat pos gi
  | r + 1, pos, gi =>
    let p := directEnd g pos
    nodeIndex g rules r (edgeEnd g (at_s g p).toNat (p + 1)) (addNodeIndex gi g pos)

abbrev RuleResume := UInt64 → UInt64 → GraphIdx → UInt64 → Words → GraphIdx
abbrev NodeResume := UInt64 → UInt64 → GraphIdx → UInt64 → UInt64 → Words → GraphIdx
abbrev EdgeResume := UInt64 → UInt64 → UInt64 → UInt64 → GraphIdx → UInt64 → UInt64 → Words → GraphIdx

structure IndexStops where
  rule : RuleResume
  node : NodeResume
  edge : EdgeResume

def runRules (z : IndexStops) : Nat → RuleResume
  | 0 => z.rule
  | k + 1 =>
    let more := «open_$block_graph_index_16» («open_$block_graph_index_18» (runRules z k))
    «open_$block_graph_index_15» more «open_$block_graph_index_17»

abbrev ruleStride : Nat := 3
abbrev ruleExit : Nat := 2

theorem rule_loop (z : IndexStops) (g : Words) (r : Nat)
    (i n : UInt64) (gi : GraphIdx) (pos : UInt64) (room : i.toNat + r = n.toNat) :
    runRules z (r + 1) i n gi pos g = ruleIndex g r pos gi ∧
    Sufficient (fun f => «$block_graph_index_15$fuel» f i n gi pos g) (ruleIndex g r pos gi) := by
  induction r generalizing i pos gi with
  | zero =>
    have last : ¬ i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    constructor
    · simp only [runRules, ruleIndex, «open_$block_graph_index_15», «open_$block_graph_index_17»,
        Id.run, pure, last, decide_false, Bool.false_eq_true, ↓reduceIte]
    · refine ⟨ruleExit, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel enough]
      simp only [ruleIndex, «$block_graph_index_15$fuel», «$block_graph_index_17$fuel»,
        last, decide_false, Bool.false_eq_true, ↓reduceIte]
      rfl
  | succ r ih =>
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    obtain ⟨next, cost, fuel⟩ := ih (i + 1) (addRuleIndex gi g pos) (directEnd g pos)
      (by rw [index_next more]; omega)
    constructor
    · rw [runRules, ruleIndex]
      simp only [«open_$block_graph_index_15», «open_$block_graph_index_16», «open_$block_graph_index_18»,
        Id.run, pure, more, decide_true, ↓reduceIte]
      exact next
    · refine ⟨cost + ruleStride, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel (show ruleStride ≤ f by omega), ruleIndex]
      simp only [«$block_graph_index_15$fuel», «$block_graph_index_16$fuel», «$block_graph_index_18$fuel»,
        more, decide_true, ↓reduceIte]
      exact fuel _ (by omega)


def runEdges (z : IndexStops) (resume : NodeResume) : Nat → EdgeResume
  | 0 => z.edge
  | k + 1 =>
    let join := «open_$block_graph_index_9» («open_$block_graph_index_13» (runEdges z resume k))
    let other := «open_$block_graph_index_12» join
    let select := «open_$block_graph_index_8» («open_$block_graph_index_10» other)
      («open_$block_graph_index_11» other)
    let step := «open_$block_graph_index_5» («open_$block_graph_index_7» join) select
    «open_$block_graph_index_4» step («open_$block_graph_index_6» («open_$block_graph_index_14» resume))

abbrev edgeExit : Nat := 3
abbrev callStride : Nat := 5
abbrev otherStride : Nat := 7

theorem edge_loop (z : IndexStops) (resume : NodeResume) (g : Words) (r : Nat)
    (i n j limit : UInt64) (gi : GraphIdx) (pos rules : UInt64)
    (room : j.toNat + r = limit.toNat) :
    let after := edgeEnd g r pos
    let result := resume (i + 1) n gi after rules g
    runEdges z resume (r + 1) i n j limit gi pos rules g = result ∧
    (Sufficient (fun f => «$block_graph_index_1$fuel» f (i + 1) n gi after rules g) result →
     Sufficient (fun f => «$block_graph_index_4$fuel» f i n j limit gi pos rules g) result) := by
  induction r generalizing j pos with
  | zero =>
    have last : ¬ j < limit := by rw [UInt64.lt_iff_toNat_lt]; omega
    constructor
    · simp only [runEdges, edgeEnd, «open_$block_graph_index_4», «open_$block_graph_index_6»,
        «open_$block_graph_index_14», Id.run, pure, last, decide_false, Bool.false_eq_true, ↓reduceIte]
    · rintro ⟨cost, fuel⟩
      refine ⟨cost + edgeExit, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel (show edgeExit ≤ f by omega)]
      simp only [«$block_graph_index_4$fuel», «$block_graph_index_6$fuel», «$block_graph_index_14$fuel»,
        last, decide_false, Bool.false_eq_true, ↓reduceIte]
      exact fuel _ (by omega)
  | succ r ih =>
    have more : j < limit := by rw [UInt64.lt_iff_toNat_lt]; omega
    let width := if at_s g pos = EDGE_CALL then callWidth else
      if at_s g pos = EDGE_HANDLER then handlerWidth else unresolvedWidth
    obtain ⟨next, enough⟩ := ih (j + 1) (pos + width) (by rw [index_next more]; omega)
    dsimp only [edgeEnd, EDGE_CALL, EDGE_HANDLER]
    constructor
    · rw [runEdges]
      simp only [«open_$block_graph_index_4», «open_$block_graph_index_5», «open_$block_graph_index_7»,
        «open_$block_graph_index_8», «open_$block_graph_index_10», «open_$block_graph_index_11»,
        «open_$block_graph_index_12», «open_$block_graph_index_9», «open_$block_graph_index_13»,
        Id.run, pure, more, decide_true, ↓reduceIte, beq_iff_eq]
      unfold width EDGE_CALL EDGE_HANDLER at next
      split
      · rename_i tag
        simp only [tag, ↓reduceIte] at next ⊢
        exact next
      · rename_i tag
        simp only [tag, ↓reduceIte] at next ⊢
        split <;> rename_i kind <;> simp only [kind, ↓reduceIte] at next ⊢ <;> exact next
    · intro ready
      obtain ⟨cost, fuel⟩ := enough ready
      unfold width EDGE_CALL EDGE_HANDLER at fuel
      refine ⟨cost + otherStride, ?_⟩
      intro f large
      have stride : callStride ≤ otherStride := by decide
      by_cases call : at_s g pos = 0
      · rw [← Nat.sub_add_cancel (show callStride ≤ f by omega)]
        simp only [«$block_graph_index_4$fuel», «$block_graph_index_5$fuel», «$block_graph_index_7$fuel»,
          «$block_graph_index_9$fuel», «$block_graph_index_13$fuel», more, decide_true, ↓reduceIte,
          beq_iff_eq, call] at fuel ⊢
        exact fuel (f - callStride) (by omega)
      · rw [← Nat.sub_add_cancel (show otherStride ≤ f by omega)]
        by_cases kind : at_s g pos = 1 <;>
          simp only [«$block_graph_index_4$fuel», «$block_graph_index_5$fuel», «$block_graph_index_8$fuel»,
            «$block_graph_index_10$fuel», «$block_graph_index_11$fuel», «$block_graph_index_12$fuel»,
            «$block_graph_index_9$fuel», «$block_graph_index_13$fuel», more, decide_true, ↓reduceIte,
            beq_iff_eq, call, kind, show (1 : UInt64) ≠ 0 by decide] at fuel ⊢ <;>
          exact fuel (f - otherStride) (by omega)

def runNodes (z : IndexStops) : Nat → NodeResume
  | 0 => z.node
  | k + 1 =>
    let scan : EdgeResume := fun i n j limit =>
      runEdges z (runNodes z k) (limit.toNat + 1) i n j limit
    let finish : RuleResume := fun i n => runRules z (n.toNat + 1) i n
    «open_$block_graph_index_1» («open_$block_graph_index_2» scan) («open_$block_graph_index_3» finish)

abbrev nodeStride : Nat := 2

theorem node_loop (z : IndexStops) (g : Words) (r : Nat) (i n : UInt64)
    (gi : GraphIdx) (pos rules : UInt64) (room : i.toNat + r = n.toNat) :
    runNodes z (r + 1) i n gi pos rules g = nodeIndex g rules r pos gi ∧
    Sufficient (fun f => «$block_graph_index_1$fuel» f i n gi pos rules g)
      (nodeIndex g rules r pos gi) := by
  induction r generalizing i pos gi with
  | zero =>
    have last : ¬ i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    obtain ⟨next, cost, fuel⟩ := rule_loop z g rules.toNat 0 rules gi pos (by simp)
    constructor
    · rw [runNodes, nodeIndex]
      simp only [«open_$block_graph_index_1», «open_$block_graph_index_3», Id.run, pure,
        last, decide_false, Bool.false_eq_true, ↓reduceIte]
      exact next
    · refine ⟨cost + nodeStride, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel (show nodeStride ≤ f by omega), nodeIndex]
      simp only [«$block_graph_index_1$fuel», «$block_graph_index_3$fuel»,
        last, decide_false, Bool.false_eq_true, ↓reduceIte]
      exact fuel _ (by omega)
  | succ r ih =>
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    let p := directEnd g pos
    let limit := at_s g p
    obtain ⟨next, ready⟩ := ih (i + 1) (addNodeIndex gi g pos) (edgeEnd g limit.toNat (p + 1))
      (by rw [index_next more]; omega)
    obtain ⟨scan, enough⟩ := edge_loop z (runNodes z (r + 1)) g limit.toNat i n 0 limit
      (addNodeIndex gi g pos) (p + 1) rules (by simp)
    rw [next] at scan enough
    obtain ⟨cost, fuel⟩ := enough ready
    constructor
    · rw [runNodes, nodeIndex]
      simp only [«open_$block_graph_index_1», «open_$block_graph_index_2», Id.run, pure,
        more, decide_true, ↓reduceIte]
      exact scan
    · refine ⟨cost + nodeStride, ?_⟩
      intro f large
      rw [← Nat.sub_add_cancel (show nodeStride ≤ f by omega), nodeIndex]
      simp only [«$block_graph_index_1$fuel», «$block_graph_index_2$fuel»,
        more, decide_true, ↓reduceIte]
      exact fuel _ (by omega)

def indexed (z : IndexStops) (g : Words) : GraphIdx :=
  open_graph_index («open_$block_graph_index_0» (runNodes z ((at_s g nodeCountField).toNat + 1))) g

def emptyIndex : GraphIdx := ⟨#[], #[], #[], #[], #[], #[]⟩
abbrev indexEntry : Nat := 2

theorem emitted_index (z : IndexStops) (g : Words) :
    indexed z g = nodeIndex g (at_s g ruleCountField) (at_s g nodeCountField).toNat graphStart emptyIndex ∧
    Sufficient (fun f => «graph_index$fuel» f g) (indexed z g) := by
  let nodes := at_s g nodeCountField
  obtain ⟨run, cost, fuel⟩ := node_loop z g nodes.toNat 0 nodes emptyIndex graphStart
    (at_s g ruleCountField) (by simp)
  constructor
  · exact run
  · refine ⟨cost + indexEntry, ?_⟩
    intro f large
    rw [← Nat.sub_add_cancel (show indexEntry ≤ f by omega)]
    simp only [«graph_index$fuel», «$block_graph_index_0$fuel»]
    rw [show indexed z g = _ from run]
    exact fuel _ (by omega)

structure DefinitionId where
  pkg : UInt64
  item : UInt64

inductive GraphEdge where
  | call (callee : DefinitionId)
  | handler (effect handler : DefinitionId)
  | unresolved (note : UInt64)

def GraphEdge.pack : GraphEdge → List UInt64
  | .call c => [EDGE_CALL, c.pkg, c.item]
  | .handler e h => [EDGE_HANDLER, e.pkg, e.item, h.pkg, h.item]
  | .unresolved n => [EDGE_UNRESOLVED, n]

structure RuleRow where
  id : DefinitionId
  direct : List UInt64

structure NodeRow extends RuleRow where
  edges : List GraphEdge

def RuleRow.pack (r : RuleRow) : List UInt64 :=
  r.id.pkg :: r.id.item :: r.direct.length.toUInt64 :: r.direct

def NodeRow.pack (n : NodeRow) : List UInt64 :=
  n.toRuleRow.pack ++ n.edges.length.toUInt64 :: n.edges.flatMap GraphEdge.pack

def packGraph (nodes : List NodeRow) (rules : List RuleRow) : Words :=
  (nodes.length.toUInt64 :: rules.length.toUInt64 ::
    (nodes.flatMap NodeRow.pack ++ rules.flatMap RuleRow.pack)).toArray

structure Segment (g : Words) (p : Nat) (data : List UInt64) : Prop where
  fits : g.size < 2^64
  read : ∃ pre post, g.toList = pre ++ data ++ post ∧ pre.length = p

theorem segment_split {g : Words} {p : Nat} {xs ys : List UInt64} (h : Segment g p (xs ++ ys)) :
    Segment g p xs ∧ Segment g (p + xs.length) ys := by
  obtain ⟨pre, post, eq, len⟩ := h.read
  exact ⟨⟨h.fits, pre, ys ++ post, by simp [eq, List.append_assoc], len⟩,
    h.fits, pre ++ xs, post, by simp [eq, List.append_assoc], by simp [len]⟩

theorem segment_bound {g : Words} {p : Nat} {xs : List UInt64} (h : Segment g p xs) :
    p + xs.length < 2^64 := by
  obtain ⟨pre, post, eq, len⟩ := h.read
  have fits := h.fits
  have size := congrArg List.length eq
  simp only [Array.length_toList, List.length_append] at size
  omega

theorem segment_head {g : Words} {p : UInt64} {w : UInt64} {xs : List UInt64}
    (h : Segment g p.toNat (w :: xs)) : at_s g p = w := by
  obtain ⟨pre, post, eq, len⟩ := h.read
  apply word_present
  rw [← Array.getElem?_toList, eq, ← len, List.append_assoc, List.getElem?_append_right (by omega)]
  simp

theorem segment_tail {g : Words} {p : UInt64} {w : UInt64} {xs : List UInt64}
    (h : Segment g p.toNat (w :: xs)) : Segment g (p + 1).toNat xs ∧ (p + 1).toNat = p.toNat + 1 := by
  have bound := segment_bound h
  simp only [List.length_cons] at bound
  have next : (p + 1).toNat = p.toNat + 1 := by
    rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
  exact ⟨next.symm ▸ (segment_split (xs := [w]) (ys := xs) h).2, next⟩

theorem edge_offsets {g : Words} {p : UInt64} {es : List GraphEdge}
    (h : Segment g p.toNat (es.flatMap GraphEdge.pack)) :
    (edgeEnd g es.length p).toNat = p.toNat + (es.flatMap GraphEdge.pack).length ∧
    es.length ≤ (es.flatMap GraphEdge.pack).length := by
  induction es generalizing p with
  | nil => simp [edgeEnd]
  | cons e rest ih =>
    simp only [List.flatMap_cons] at h
    obtain ⟨first, tail⟩ := segment_split h
    let width := if at_s g p = EDGE_CALL then callWidth else
      if at_s g p = EDGE_HANDLER then handlerWidth else unresolvedWidth
    have size : width.toNat = e.pack.length ∧ 1 ≤ e.pack.length := by
      cases e <;> simp only [GraphEdge.pack] at first <;> unfold width <;>
        rw [segment_head first] <;> simp [GraphEdge.pack, EDGE_CALL, EDGE_HANDLER, EDGE_UNRESOLVED,
          callWidth, handlerWidth, unresolvedWidth]
    have bound := segment_bound first
    have next : (p + width).toNat = p.toNat + e.pack.length := by
      rw [UInt64.toNat_add, size.1, Nat.mod_eq_of_lt bound]
    rw [← next] at tail
    obtain ⟨offset, count⟩ := ih tail
    simp only [List.length_cons, edgeEnd, List.flatMap_cons, List.length_append]
    constructor
    · exact offset.trans (by omega)
    · omega

theorem direct_offsets {g : Words} {p : UInt64} {r : RuleRow}
    (h : Segment g p.toNat r.pack) :
    at_s g p = r.id.pkg ∧ at_s g (p + 1) = r.id.item ∧
    p + definitionWidth = (p.toNat + definitionWidth.toNat).toUInt64 ∧
    (directEnd g p).toNat = p.toNat + r.pack.length ∧ 1 ≤ r.pack.length := by
  have bound := segment_bound h
  have item := (segment_tail h).1
  have nd := segment_head (segment_tail item).1
  have addr : p + definitionWidth = (p.toNat + definitionWidth.toNat).toUInt64 := by
    rw [← UInt64.toNat_inj, UInt64.toNat_add]
    rfl
  refine ⟨segment_head h, segment_head item, addr, ?_, ?_⟩
  · dsimp only [directEnd]
    rw [show p + definitionWidth = p + 1 + 1 by rw [UInt64.add_assoc]; rfl, nd]
    simp only [RuleRow.pack, List.length_cons, UInt64.toNat_add, UInt64.toNat_one,
      show r.direct.length.toUInt64.toNat = r.direct.length % 2^64 from rfl] at bound ⊢
    omega
  · simp [RuleRow.pack]

def nodeEnd (g : Words) (p : UInt64) : UInt64 :=
  let ne := directEnd g p
  edgeEnd g (at_s g ne).toNat (ne + 1)

theorem node_offsets {g : Words} {p : UInt64} {n : NodeRow}
    (h : Segment g p.toNat n.pack) :
    (nodeEnd g p).toNat = p.toNat + n.pack.length ∧ 1 ≤ n.pack.length := by
  unfold NodeRow.pack at h
  obtain ⟨row, edges⟩ := segment_split h
  obtain ⟨_, _, _, nd, positive⟩ := direct_offsets row
  rw [← nd] at edges
  obtain ⟨es, step⟩ := segment_tail edges
  obtain ⟨next, size⟩ := edge_offsets es
  have bound := segment_bound es
  have exactSize : n.edges.length.toUInt64.toNat = n.edges.length :=
    Nat.mod_eq_of_lt (show n.edges.length < 2^64 by omega)
  simp only [nodeEnd, segment_head edges, exactSize, next, NodeRow.pack, List.length_append, List.length_cons]
  omega

def bodyOffsets {α : Type} (pack : α → List UInt64) : Nat → List α → List UInt64
  | _, [] => []
  | p, a :: rest =>
    (p + definitionWidth.toNat).toUInt64 :: bodyOffsets pack (p + (pack a).length) rest

def withRules (gi : GraphIdx) (p : Nat) (rules : List RuleRow) : GraphIdx :=
  { gi with
    rule_pkg := gi.rule_pkg ++ (rules.map (·.id.pkg)).toArray
    rule_item := gi.rule_item ++ (rules.map (·.id.item)).toArray
    rule_pos := gi.rule_pos ++ (bodyOffsets RuleRow.pack p rules).toArray }

def withNodes (gi : GraphIdx) (p : Nat) (nodes : List NodeRow) : GraphIdx :=
  { gi with
    node_pkg := gi.node_pkg ++ (nodes.map (·.id.pkg)).toArray
    node_item := gi.node_item ++ (nodes.map (·.id.item)).toArray
    node_pos := gi.node_pos ++ (bodyOffsets NodeRow.pack p nodes).toArray }

theorem packed_rules {g : Words} {p : UInt64} {rules : List RuleRow}
    (h : Segment g p.toNat (rules.flatMap RuleRow.pack)) (gi : GraphIdx) :
    ruleIndex g rules.length p gi = withRules gi p.toNat rules ∧
    rules.length ≤ (rules.flatMap RuleRow.pack).length := by
  induction rules generalizing p gi with
  | nil => simp [ruleIndex, withRules, bodyOffsets]
  | cons r rest ih =>
    simp only [List.flatMap_cons] at h
    obtain ⟨first, tail⟩ := segment_split h
    obtain ⟨pkg, item, addr, nd, pos⟩ := direct_offsets first
    rw [← nd] at tail
    obtain ⟨next, size⟩ := ih tail (addRuleIndex gi g p)
    simp only [List.length_cons, ruleIndex, next, List.flatMap_cons, List.length_append]
    constructor
    · simp only [withRules, addRuleIndex, nd, bodyOffsets, pkg, item, addr, List.map_cons,
        Array.push_eq_append, Array.append_assoc, ← List.toArray_cons]
    · omega

theorem packed_nodes {g : Words} {p : UInt64} {nodes : List NodeRow}
    (h : Segment g p.toNat (nodes.flatMap NodeRow.pack)) (gi : GraphIdx) (rules : UInt64) :
    ∃ q : UInt64, q.toNat = p.toNat + (nodes.flatMap NodeRow.pack).length ∧
      nodeIndex g rules nodes.length p gi = ruleIndex g rules.toNat q (withNodes gi p.toNat nodes) ∧
      nodes.length ≤ (nodes.flatMap NodeRow.pack).length := by
  induction nodes generalizing p gi with
  | nil => exact ⟨p, by simp, by simp [nodeIndex, withNodes, bodyOffsets], by simp⟩
  | cons n rest ih =>
    simp only [List.flatMap_cons] at h
    obtain ⟨first, tail⟩ := segment_split h
    obtain ⟨ne, pos⟩ := node_offsets first
    unfold NodeRow.pack at first
    obtain ⟨pkg, item, addr, _, _⟩ := direct_offsets (segment_split first).1
    rw [← ne] at tail
    obtain ⟨q, offset, next, size⟩ := ih tail (addNodeIndex gi g p)
    simp only [List.length_cons, nodeIndex, List.flatMap_cons, List.length_append]
    refine ⟨q, by omega, ?_, by omega⟩
    apply next.trans
    simp only [withNodes, addNodeIndex, ne, bodyOffsets, pkg, item, addr, List.map_cons,
      Array.push_eq_append, Array.append_assoc, ← List.toArray_cons]

def graphColumns (nodes : List NodeRow) (rules : List RuleRow) : GraphIdx :=
  withRules (withNodes emptyIndex graphStart.toNat nodes)
    (graphStart.toNat + (nodes.flatMap NodeRow.pack).length) rules

theorem packed_index (z : IndexStops) (nodes : List NodeRow) (rules : List RuleRow)
    (fits : (packGraph nodes rules).size < 2^64) :
    indexed z (packGraph nodes rules) = graphColumns nodes rules := by
  let g := packGraph nodes rules
  have table : Segment g nodeCountField.toNat (nodes.length.toUInt64 :: rules.length.toUInt64 ::
      (nodes.flatMap NodeRow.pack ++ rules.flatMap RuleRow.pack)) :=
    ⟨fits, [], [], by simp [g, packGraph], rfl⟩
  have row : Segment g graphStart.toNat (nodes.flatMap NodeRow.pack ++ rules.flatMap RuleRow.pack) :=
    (segment_tail (segment_tail table).1).1
  obtain ⟨ns, rs⟩ := segment_split row
  obtain ⟨q, offset, run, bound⟩ := packed_nodes ns emptyIndex (at_s g ruleCountField)
  rw [← offset] at rs
  obtain ⟨finish, size⟩ := packed_rules rs (withNodes emptyIndex graphStart.toNat nodes)
  have smallN := segment_bound ns
  have smallR := segment_bound rs
  have countN : (at_s g nodeCountField).toNat = nodes.length := by
    rw [segment_head table]
    exact Nat.mod_eq_of_lt (show nodes.length < 2^64 by omega)
  have countR : (at_s g ruleCountField).toNat = rules.length := by
    rw [show at_s g ruleCountField = _ from segment_head (segment_tail table).1]
    exact Nat.mod_eq_of_lt (show rules.length < 2^64 by omega)
  rw [show indexed z g = _ from (emitted_index z g).1, countN, run, countR, finish, offset]
  rfl

theorem indexed_gate {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow} {ops : List UInt64}
    (tab : ExpansionTable x rows) (table : OperationTable x ops)
    (z : GateStops) (stops : IndexStops) (requirements : GraphLookup)
    (nodes : List NodeRow) (rules : List RuleRow)
    (fits : (packGraph nodes rules).size < 2^64) :
    let graph : GraphCalls := ⟨fun _ => graphColumns nodes rules, requirements⟩
    let g := packGraph nodes rules
    (∀ row ∈ ops, wd x (row + originCount) ≠ 0 → ∀ s, LookupReady graph g x row s) →
    ValidResponses t rows graph g x ops →
    Sufficient (fun f => «fg_gate$fuel» f g x) (runGate z graph g x) ∧
    GateTrace t rows graph g x ops 0 initialScratch (stampRows rows.toList 0 #[]) (runGate z graph g x) := by
  intro graph g lookup valid
  apply emitted_gate tab table z graph g _ lookup valid
  have index := (emitted_index stops (packGraph nodes rules)).2
  rw [packed_index stops nodes rules fits] at index
  exact index

open ForgeHost

abbrev FindResume := UInt64 → UInt64 → UInt64 → Words → Words → UInt64 → UInt64

def runFind (stop : FindResume) : Nat → FindResume
  | 0 => stop
  | k + 1 =>
    let next := «open_$block_find_definition_11» (runFind stop k)
    let more := «open_$block_find_definition_8» («open_$block_find_definition_9» next)
    let check := «open_$block_find_definition_6» «open_$block_find_definition_7» more
    let pkg := «open_$block_find_definition_2» («open_$block_find_definition_4» check)
      («open_$block_find_definition_5» check)
    «open_$block_find_definition_1» pkg «open_$block_find_definition_3»

def scanDefinitions (pkgs items : Words) (key : DefinitionId) : Nat → UInt64 → UInt64
  | 0, _ => GATE_NONE
  | r + 1, i =>
    if at_c pkgs i = key.pkg ∧ at_c items i = key.item then i
    else scanDefinitions pkgs items key r (i + 1)

abbrev findStride : Nat := 7
abbrev findExit : Nat := 2

theorem find_loop (stop : FindResume) (pkgs items : Words) (key : DefinitionId)
    (r : Nat) (i n : UInt64) (room : i.toNat + r = n.toNat) :
    runFind stop (r + 1) i n key.item items pkgs key.pkg = scanDefinitions pkgs items key r i ∧
    Sufficient (fun f => «$block_find_definition_1$fuel» f i n key.item items pkgs key.pkg)
      (scanDefinitions pkgs items key r i) := by
  induction r generalizing i with
  | zero =>
    have last : ¬ i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    constructor
    · simp only [runFind, «open_$block_find_definition_1», «open_$block_find_definition_3»,
        Id.run, pure, last, decide_false, Bool.false_eq_true, ↓reduceIte]
      rfl
    · refine ⟨findExit, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel enough]
      simp only [«$block_find_definition_1$fuel», «$block_find_definition_3$fuel»,
        last, decide_false, Bool.false_eq_true, ↓reduceIte]
      rfl
  | succ r ih =>
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    obtain ⟨next, cost, fuel⟩ := ih (i + 1) (by rw [index_next more]; omega)
    constructor
    · rw [runFind, scanDefinitions]
      by_cases pkg : at_c pkgs i = key.pkg <;> by_cases item : at_c items i = key.item <;>
        simp only [«open_$block_find_definition_1», «open_$block_find_definition_2»,
          «open_$block_find_definition_4», «open_$block_find_definition_5»,
          «open_$block_find_definition_6», «open_$block_find_definition_7»,
          «open_$block_find_definition_8», «open_$block_find_definition_9»,
          «open_$block_find_definition_11», Id.run, pure, more, decide_true, beq_iff_eq,
          pkg, item, true_and, false_and, Bool.false_eq_true, ↓reduceIte, next]
    · refine ⟨cost + findStride, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel (show findStride ≤ f by omega), scanDefinitions]
      by_cases pkg : at_c pkgs i = key.pkg <;> by_cases item : at_c items i = key.item <;>
        simp only [«$block_find_definition_1$fuel», «$block_find_definition_2$fuel»,
          «$block_find_definition_4$fuel», «$block_find_definition_5$fuel»,
          «$block_find_definition_6$fuel», «$block_find_definition_7$fuel»,
          «$block_find_definition_8$fuel», «$block_find_definition_9$fuel»,
          «$block_find_definition_11$fuel», more, decide_true, beq_iff_eq, pkg, item,
          true_and, false_and, Bool.false_eq_true, ↓reduceIte]
      all_goals first | rfl | exact fuel (f - findStride) (by omega)

def findDefinition (stop : FindResume) (pkgs items : Words) (key : DefinitionId) : UInt64 :=
  open_find_definition («open_$block_find_definition_0» (runFind stop (pkgs.size.toUInt64.toNat + 1)))
    pkgs items key.pkg key.item

abbrev findEntry : Nat := 2

theorem emitted_find (stop : FindResume) (pkgs items : Words) (key : DefinitionId) :
    findDefinition stop pkgs items key = scanDefinitions pkgs items key pkgs.size.toUInt64.toNat 0 ∧
    Sufficient (fun f => «find_definition$fuel» f pkgs items key.pkg key.item)
      (findDefinition stop pkgs items key) := by
  obtain ⟨run, cost, fuel⟩ := find_loop stop pkgs items key pkgs.size.toUInt64.toNat 0
    pkgs.size.toUInt64 (by simp)
  constructor
  · exact run
  · refine ⟨cost + findEntry, ?_⟩
    intro f enough
    rw [← Nat.sub_add_cancel (show findEntry ≤ f by omega), show findDefinition stop pkgs items key = _ from run]
    simp only [«find_definition$fuel», «$block_find_definition_0$fuel»]
    exact fuel _ (by omega)

def sameDefinition (key d : DefinitionId) : Bool :=
  d.pkg == key.pkg && d.item == key.item

def firstDefinition (keys : List DefinitionId) (key : DefinitionId) (start : Nat) : UInt64 :=
  match keys.findIdx? (sameDefinition key) with
  | none => GATE_NONE
  | some j => (start + j).toUInt64

theorem scan_first {keys : List DefinitionId} {pkgs items : Words} {i : UInt64}
    (left : Segment pkgs i.toNat (keys.map (·.pkg)))
    (right : Segment items i.toNat (keys.map (·.item))) (key : DefinitionId) :
    scanDefinitions pkgs items key keys.length i = firstDefinition keys key i.toNat := by
  induction keys generalizing i with
  | nil => rfl
  | cons d rest ih =>
    have pkg : at_c pkgs i = d.pkg := segment_head left
    have item : at_c items i = d.item := segment_head right
    have next := ih (segment_tail left).1 (segment_tail right).1
    simp only [List.length_cons, scanDefinitions, pkg, item, firstDefinition, List.findIdx?_cons,
      sameDefinition, Bool.and_eq_true, beq_iff_eq]
    split
    · simp
    · rw [next, (segment_tail left).2]
      unfold firstDefinition
      cases rest.findIdx? (sameDefinition key) <;> simp [Nat.add_assoc, Nat.add_comm]

theorem find_first (stop : FindResume) (keys : List DefinitionId) (key : DefinitionId)
    (fits : keys.length < 2^64) :
    findDefinition stop (keys.map (·.pkg)).toArray (keys.map (·.item)).toArray key =
      firstDefinition keys key 0 := by
  have size : (keys.map (·.pkg)).toArray.size.toUInt64.toNat = keys.length := by
    rw [List.size_toArray, List.length_map]
    exact Nat.mod_eq_of_lt fits
  rw [(emitted_find stop _ _ key).1, size]
  exact scan_first ⟨by simpa, [], [], by simp, rfl⟩ ⟨by simpa, [], [], by simp, rfl⟩ key

theorem same_definition {key d : DefinitionId} : sameDefinition key d = true ↔ d = key := by
  cases d
  cases key
  simp [sameDefinition]

theorem first_missing {keys : List DefinitionId} {key : DefinitionId}
    (room : keys.length ≤ GATE_NONE.toNat) :
    firstDefinition keys key 0 = GATE_NONE ↔ key ∉ keys := by
  unfold firstDefinition
  cases result : keys.findIdx? (sameDefinition key) with
  | none =>
    simp only [eq_self, true_iff]
    intro h
    have absent := (List.findIdx?_eq_none_iff.mp result) key h
    simp [sameDefinition] at absent
  | some j =>
    obtain ⟨bound, found, _⟩ := List.findIdx?_eq_some_iff_getElem.mp result
    have equal : keys[j] = key := same_definition.mp found
    have present : key ∈ keys := equal ▸ List.getElem_mem bound
    have fits := UInt64.toNat_lt GATE_NONE
    have size : j.toUInt64.toNat = j := Nat.mod_eq_of_lt (show j < 2^64 by omega)
    simp only [Nat.zero_add, present, not_true_eq_false, iff_false, ← UInt64.toNat_inj, size]
    omega

theorem first_present {keys : List DefinitionId} {key : DefinitionId}
    (room : keys.length ≤ GATE_NONE.toNat) {j : Nat} (bound : j < keys.length) :
    firstDefinition keys key 0 = j.toUInt64 ↔
      keys[j] = key ∧ ∀ i, (h : i < j) → keys[i] ≠ key := by
  have fits := UInt64.toNat_lt GATE_NONE
  have size : j.toUInt64.toNat = j := Nat.mod_eq_of_lt (show j < 2^64 by omega)
  suffices firstDefinition keys key 0 = j.toUInt64 ↔ keys.findIdx? (sameDefinition key) = some j by
    rw [this, List.findIdx?_eq_some_iff_getElem]
    simp [bound, same_definition]
  unfold firstDefinition
  cases result : keys.findIdx? (sameDefinition key) with
  | none =>
    simp only [reduceCtorEq, iff_false, ← UInt64.toNat_inj, size]
    omega
  | some k =>
    obtain ⟨lt, _⟩ := List.findIdx?_eq_some_iff_getElem.mp result
    have len : k.toUInt64.toNat = k := Nat.mod_eq_of_lt (show k < 2^64 by omega)
    simp only [Nat.zero_add, Option.some.injEq, ← UInt64.toNat_inj, size, len]

def DefinitionSearch (stop : FindResume) (pkgs items : Words)
    (keys : List DefinitionId) (key : DefinitionId) : Prop :=
  let result := findDefinition stop pkgs items key
  Sufficient (fun f => «find_definition$fuel» f pkgs items key.pkg key.item) result ∧
  (result = GATE_NONE ↔ key ∉ keys) ∧
  (∀ j, (h : j < keys.length) → (result = j.toUInt64 ↔
    keys[j] = key ∧ ∀ i, (lt : i < j) → keys[i] ≠ key))

theorem definition_search (stop : FindResume) (keys : List DefinitionId) (key : DefinitionId)
    (room : keys.length ≤ GATE_NONE.toNat) :
    DefinitionSearch stop (keys.map (·.pkg)).toArray (keys.map (·.item)).toArray keys key := by
  have fits := UInt64.toNat_lt GATE_NONE
  refine ⟨(emitted_find stop _ _ key).2, ?_⟩
  rw [find_first stop keys key (by omega)]
  exact ⟨first_missing room, fun _ h => first_present room h⟩

theorem indexed_search (stop : FindResume) (stops : IndexStops)
    (nodes : List NodeRow) (rules : List RuleRow) (key : DefinitionId)
    (fits : (packGraph nodes rules).size < 2^64)
    (nodeRoom : nodes.length ≤ GATE_NONE.toNat) (ruleRoom : rules.length ≤ GATE_NONE.toNat) :
    let gi := indexed stops (packGraph nodes rules)
    DefinitionSearch stop gi.node_pkg gi.node_item (nodes.map (·.id)) key ∧
    DefinitionSearch stop gi.rule_pkg gi.rule_item (rules.map (·.id)) key := by
  rw [packed_index stops nodes rules fits]
  have ns := definition_search stop (nodes.map (·.id)) key (by simpa)
  have rs := definition_search stop (rules.map (·.id)) key (by simpa)
  simp only [List.map_map, Function.comp_def] at ns rs
  simp only [graphColumns, withNodes, withRules, emptyIndex, Array.empty_append]
  exact ⟨ns, rs⟩

open ForgeHost

def runEnqueue (stop : FindResume) (b : Bfs) (key : DefinitionId) (parent : UInt64) : Unit × Bfs :=
  let search := fun packages items pkg item => findDefinition stop packages items ⟨pkg, item⟩
  let add := «open_$block_enqueue_1» «open_$block_enqueue_3»
  let skip := «open_$block_enqueue_2» «open_$block_enqueue_3»
  open_enqueue («open_$block_enqueue_0» search add skip) b key.pkg key.item parent

def insertVisit (b : Bfs) (key : DefinitionId) (parent : UInt64) : Bfs :=
  { b with
    par_pkg := b.par_pkg.push key.pkg
    par_item := b.par_item.push key.item
    par_parent := b.par_parent.push parent
    q := b.q.push b.par_pkg.size.toUInt64 }

abbrev enqueueBranches : Nat := 2
abbrev enqueueCost : Nat := 2 + enqueueBranches

theorem emitted_enqueue (stop : FindResume) (b : Bfs) (key : DefinitionId) (parent : UInt64) :
    let result := runEnqueue stop b key parent
    let found := findDefinition stop b.par_pkg b.par_item key
    result = ((), if found = GATE_NONE then insertVisit b key parent else b) ∧
    Sufficient (fun f => «enqueue$fuel» f b key.pkg key.item parent) result := by
  obtain ⟨cost, fuel⟩ := (emitted_find stop b.par_pkg b.par_item key).2
  constructor
  · simp only [runEnqueue, open_enqueue, «open_$block_enqueue_0», «open_$block_enqueue_1»,
      «open_$block_enqueue_2», «open_$block_enqueue_3», Id.run, pure, beq_iff_eq]
    split <;> split <;> first | rfl | contradiction
  · refine ⟨cost + enqueueCost, ?_⟩
    intro f enough
    let spare := f - enqueueCost
    have total : f = spare + enqueueCost := by unfold spare; omega
    have lookup := fuel (spare + enqueueBranches) (by unfold spare; omega)
    rw [total]
    simp only [«enqueue$fuel», «$block_enqueue_0$fuel», lookup, Option.bind_eq_bind, Option.bind_some,
      «$block_enqueue_1$fuel», «$block_enqueue_2$fuel», «$block_enqueue_3$fuel», runEnqueue,
      open_enqueue, «open_$block_enqueue_0», «open_$block_enqueue_1», «open_$block_enqueue_2»,
      «open_$block_enqueue_3», Id.run, pure, beq_iff_eq]
    split <;> rfl

structure QueueColumns (b : Bfs) (ids : List DefinitionId) (parents : List UInt64) : Prop where
  packages : b.par_pkg = (ids.map (·.pkg)).toArray
  items : b.par_item = (ids.map (·.item)).toArray
  ancestors : b.par_parent = parents.toArray
  queue : b.q = ((List.range ids.length).map Nat.toUInt64).toArray

theorem empty_queue (b : Bfs) : QueueColumns (bfs_clear b).2 [] [] :=
  ⟨rfl, rfl, rfl, rfl⟩

theorem extend_queue {b : Bfs} {ids : List DefinitionId} {parents : List UInt64}
    (columns : QueueColumns b ids parents) (key : DefinitionId) (parent : UInt64) :
    QueueColumns (insertVisit b key parent) (ids ++ [key]) (parents ++ [parent]) := by
  constructor <;> simp [insertVisit, columns.packages, columns.items, columns.ancestors, columns.queue,
    List.range_succ]

theorem enqueue_first {b : Bfs} {ids : List DefinitionId} {parents : List UInt64}
    (columns : QueueColumns b ids parents) (room : ids.length ≤ GATE_NONE.toNat)
    (stop : FindResume) (key : DefinitionId) (parent : UInt64) :
    let result := runEnqueue stop b key parent
    (key ∈ ids → result.2 = b) ∧
    (key ∉ ids → result.2 = insertVisit b key parent ∧
      QueueColumns result.2 (ids ++ [key]) (parents ++ [parent])) := by
  have absent := (definition_search stop ids key room).2.1
  rw [← columns.packages, ← columns.items] at absent
  rw [(emitted_enqueue stop b key parent).1]
  constructor
  · intro old
    simp [absent, old]
  · intro fresh
    simp only [absent, fresh]
    exact ⟨rfl, extend_queue columns key parent⟩

abbrev GraphStep := DefinitionId → DefinitionId → Prop

inductive ReachableId (edge : GraphStep) (root : DefinitionId) : DefinitionId → Prop where
  | start : ReachableId edge root root
  | link {a b} : ReachableId edge root a → edge a b → ReachableId edge root b

inductive Discovery (edge : GraphStep) (root : DefinitionId) :
    List DefinitionId → List UInt64 → Prop where
  | start : Discovery edge root [root] [GATE_NONE]
  | step {ids parents parent src dst} :
      Discovery edge root ids parents → ids[UInt64.toNat parent]? = some src →
      edge src dst → dst ∉ ids → Discovery edge root (ids ++ [dst]) (parents ++ [parent])

theorem discovery_order {edge : GraphStep} {root : DefinitionId}
    {ids : List DefinitionId} {parents : List UInt64} (tree : Discovery edge root ids parents) :
    ids.Nodup ∧ parents.length = ids.length ∧ root ∈ ids ∧
    ∀ i p, parents[i]? = some p → (i = 0 ∧ p = GATE_NONE) ∨ p.toNat < i := by
  induction tree with
  | start =>
    refine ⟨by simp, rfl, by simp, ?_⟩
    intro i p h
    cases i <;> simp_all
  | @step ids parents parent src dst _ fromId _ fresh ih =>
    obtain ⟨unique, count, start, order⟩ := ih
    refine ⟨?_, by simp [count], by simp [start], ?_⟩
    · exact List.nodup_append.mpr ⟨unique, by simp, by
        intro a member b only
        simp at only
        exact fun eq => fresh ((eq.trans only) ▸ member)⟩
    · intro i p h
      by_cases before : i < parents.length
      · rw [List.getElem?_append_left before] at h
        exact order i p h
      · obtain ⟨bound, _⟩ := List.getElem?_eq_some_iff.mp fromId
        rw [List.getElem?_append_right (by omega)] at h
        have last : i = parents.length := by
          have len := (List.getElem?_eq_some_iff.mp h).choose
          simp at len
          omega
        simp [last] at h
        subst p
        right
        omega

theorem discovery_sound {edge : GraphStep} {root : DefinitionId}
    {ids : List DefinitionId} {parents : List UInt64} (tree : Discovery edge root ids parents) :
    ∀ key ∈ ids, ReachableId edge root key := by
  induction tree with
  | start => simpa using ReachableId.start (edge := edge) (root := root)
  | step _ fromId link _ ih =>
    intro key h
    simp only [List.mem_append, List.mem_singleton] at h
    rcases h with old | rfl
    · exact ih _ old
    · exact .link (ih _ (List.mem_of_getElem? fromId)) link

structure Visited (edge : GraphStep) (root : DefinitionId) (b : Bfs)
    (ids : List DefinitionId) (parents : List UInt64) : Prop where
  columns : QueueColumns b ids parents
  tree : Discovery edge root ids parents

theorem root_visit (stop : FindResume) (edge : GraphStep) (root : DefinitionId) (b : Bfs) :
    Visited edge root (runEnqueue stop (bfs_clear b).2 root GATE_NONE).2 [root] [GATE_NONE] := by
  have insert := (enqueue_first (empty_queue b) (by simp) stop root GATE_NONE).2 (by simp)
  exact ⟨insert.2, .start⟩

theorem next_visit {edge : GraphStep} {root : DefinitionId} {b : Bfs}
    {ids : List DefinitionId} {parents : List UInt64} (h : Visited edge root b ids parents)
    (room : ids.length ≤ GATE_NONE.toNat) (stop : FindResume)
    (parent : UInt64) {src dst : DefinitionId}
    (fromId : ids[parent.toNat]? = some src) (link : edge src dst) :
    let result := runEnqueue stop b dst parent
    Sufficient (fun f => «enqueue$fuel» f b dst.pkg dst.item parent) result ∧
    ∃ more previous, Visited edge root result.2 more previous ∧ ids <+: more ∧
      (∀ key, key ∈ more ↔ key ∈ ids ∨ key = dst) ∧
      (dst ∈ ids → result.2 = b) := by
  have put := enqueue_first h.columns room stop dst parent
  refine ⟨(emitted_enqueue stop b dst parent).2, ?_⟩
  by_cases old : dst ∈ ids
  · refine ⟨ids, parents, by rwa [put.1 old], by simp, ?_, put.1⟩
    intro key
    exact ⟨Or.inl, fun p => p.elim id (fun eq => eq.symm ▸ old)⟩
  · exact ⟨ids ++ [dst], parents ++ [parent], ⟨(put.2 old).2, .step h.tree fromId link old⟩,
      by simp, by simp, put.1⟩

theorem queue_head {b : Bfs} {ids : List DefinitionId} {parents : List UInt64}
    (columns : QueueColumns b ids parents) (room : ids.length ≤ GATE_NONE.toNat) (i : UInt64) :
    (i < b.q.size.toUInt64 ↔ i.toNat < ids.length) ∧
    ∀ src, ids[i.toNat]? = some src →
      at_c b.q i = i ∧ at_c b.par_pkg i = src.pkg ∧ at_c b.par_item i = src.item := by
  have fits := UInt64.toNat_lt GATE_NONE
  have count : ids.length.toUInt64.toNat = ids.length :=
    Nat.mod_eq_of_lt (show ids.length < 2^64 by omega)
  rw [columns.queue, columns.packages, columns.items]
  constructor
  · simp [UInt64.lt_iff_toNat_lt, count]
  · intro src h
    obtain ⟨lt, eq⟩ := List.getElem?_eq_some_iff.mp h
    refine ⟨?_, ?_, ?_⟩ <;> apply word_present <;> simp [lt, eq]

theorem discovery_closed {edge : GraphStep} {root : DefinitionId} {ids : List DefinitionId}
    {parents : List UInt64} (tree : Discovery edge root ids parents)
    (closed : ∀ src ∈ ids, ∀ dst, edge src dst → dst ∈ ids) :
    ∀ key, key ∈ ids ↔ ReachableId edge root key := by
  intro key
  refine ⟨discovery_sound tree key, ?_⟩
  intro path
  induction path with
  | start => exact (discovery_order tree).2.2.1
  | link _ link ih => exact closed _ ih _ link


structure GraphDomain (edge : GraphStep) (root : DefinitionId) where
  keys : List DefinitionId
  start : root ∈ keys
  target : ∀ src dst, edge src dst → dst ∈ keys
  room : keys.length ≤ GATE_NONE.toNat

theorem discovery_bound {edge : GraphStep} {root : DefinitionId} {ids : List DefinitionId}
    {parents : List UInt64} (tree : Discovery edge root ids parents) (domain : GraphDomain edge root) :
    ids.length ≤ domain.keys.length := by
  apply (discovery_order tree).1.length_le_of_subset
  intro key member
  cases discovery_sound tree key member with
  | start => exact domain.start
  | link _ link => exact domain.target _ _ link

def runChildren (stop : FindResume) (b : Bfs) (parent : UInt64) (children : List DefinitionId) : Bfs :=
  children.foldl (fun state dst => (runEnqueue stop state dst parent).2) b

theorem visit_children {edge : GraphStep} {root : DefinitionId} {b : Bfs}
    {ids : List DefinitionId} {parents : List UInt64} (h : Visited edge root b ids parents)
    (domain : GraphDomain edge root) (stop : FindResume) (parent : UInt64)
    {src : DefinitionId} (fromId : ids[parent.toNat]? = some src)
    (children : List DefinitionId) (links : ∀ dst ∈ children, edge src dst) :
    ∃ more previous, Visited edge root (runChildren stop b parent children) more previous ∧
      ids <+: more ∧ (∀ key, key ∈ more ↔ key ∈ ids ∨ key ∈ children) := by
  induction children generalizing b ids parents with
  | nil => exact ⟨ids, parents, h, by simp, by simp⟩
  | cons dst rest ih =>
    have room := Nat.le_trans (discovery_bound h.tree domain) domain.room
    obtain ⟨_, more, previous, next, added, keys, _⟩ :=
      next_visit h room stop parent fromId (links dst (by simp))
    have kept : more[parent.toNat]? = some src := by
      obtain ⟨tail, eq⟩ := added
      rw [← eq, List.getElem?_append_left (List.getElem?_eq_some_iff.mp fromId).choose]
      exact fromId
    obtain ⟨final, rows, result, ext, allKeys⟩ :=
      ih next kept (fun d hd => links d (by simp [hd]))
    refine ⟨final, rows, result, added.trans ext, ?_⟩
    intro key
    rw [allKeys, keys, List.mem_cons, or_assoc]

def Processed (edge : GraphStep) (ids : List DefinitionId) (head : Nat) : Prop :=
  ∀ i < head, ∀ src, ids[i]? = some src → ∀ dst, edge src dst → dst ∈ ids

theorem process_head {edge : GraphStep} {root : DefinitionId} {b : Bfs}
    {ids : List DefinitionId} {parents : List UInt64} (h : Visited edge root b ids parents)
    (domain : GraphDomain edge root) (stop : FindResume) (head : UInt64)
    (done : Processed edge ids head.toNat)
    {src : DefinitionId} (fromId : ids[head.toNat]? = some src)
    (children : List DefinitionId) (links : ∀ dst, dst ∈ children ↔ edge src dst) :
    let qi := at_c b.q head
    let result := runChildren stop b qi children
    qi = head ∧ ∃ more previous, Visited edge root result more previous ∧
      Processed edge more (head + 1).toNat ∧
      domain.keys.length - (head + 1).toNat < domain.keys.length - head.toNat := by
  have size := discovery_bound h.tree domain
  have room := Nat.le_trans size domain.room
  have pos := (List.getElem?_eq_some_iff.mp fromId).choose
  have live := (queue_head h.columns room head).1.mpr pos
  have qi := ((queue_head h.columns room head).2 src fromId).1
  obtain ⟨more, previous, result, ext, keys⟩ :=
    visit_children h domain stop head fromId children (fun dst => (links dst).mp)
  simp only [qi, index_next live]
  refine ⟨trivial, more, previous, result, ?_, by omega⟩
  intro i bound origin hi dst link
  obtain ⟨tail, eq⟩ := ext
  rw [← eq, List.getElem?_append_left (by omega)] at hi
  apply (keys dst).mpr
  by_cases last : i = head.toNat
  · rw [last, fromId] at hi
    cases hi
    exact Or.inr ((links dst).mpr link)
  · exact Or.inl (done i (by omega) origin hi dst link)

theorem queue_complete {edge : GraphStep} {root : DefinitionId} {b : Bfs}
    {ids : List DefinitionId} {parents : List UInt64} (h : Visited edge root b ids parents)
    (domain : GraphDomain edge root) (head : UInt64)
    (done : Processed edge ids head.toNat) (exit : ¬ head < b.q.size.toUInt64) :
    ∀ key, key ∈ ids ↔ ReachableId edge root key := by
  have room := Nat.le_trans (discovery_bound h.tree domain) domain.room
  rw [(queue_head h.columns room head).1] at exit
  apply discovery_closed h.tree
  intro src member dst link
  obtain ⟨i, present⟩ := List.mem_iff_getElem?.mp member
  have pos := (List.getElem?_eq_some_iff.mp present).choose
  exact done i (by omega) src present dst link

abbrev Children := DefinitionId → List DefinitionId
def childStep (children : Children) : GraphStep := fun src dst => dst ∈ children src

-- Iterate the emitted queue updates. The caller supplies the successor
-- lists. Computing those lists from graph memory is a separate obligation.
def visitQueue (stop : FindResume) (children : Children) : Nat → UInt64 → Bfs → Bfs
  | 0, _, b => b
  | k + 1, head, b =>
    if head < b.q.size.toUInt64 then
      let i := at_c b.q head
      let src := DefinitionId.mk (at_c b.par_pkg i) (at_c b.par_item i)
      visitQueue stop children k (head + 1) (runChildren stop b i (children src))
    else b

theorem visit_closure {children : Children} {root : DefinitionId} {b : Bfs}
    {ids : List DefinitionId} {parents : List UInt64} (h : Visited (childStep children) root b ids parents)
    (domain : GraphDomain (childStep children) root) (stop : FindResume) (head : UInt64)
    (done : Processed (childStep children) ids head.toNat)
    (rounds : Nat) (enough : domain.keys.length - head.toNat < rounds) :
    let result := visitQueue stop children rounds head b
    ∃ final previous, Visited (childStep children) root result final previous ∧
      ∀ key, key ∈ final ↔ ReachableId (childStep children) root key := by
  induction rounds generalizing b ids parents head with
  | zero => omega
  | succ k ih =>
    simp only [visitQueue]
    split
    · rename_i live
      have room := Nat.le_trans (discovery_bound h.tree domain) domain.room
      have pos := (queue_head h.columns room head).1.mp live
      let src := ids[head.toNat]
      have fromId : ids[head.toNat]? = some src := List.getElem?_eq_getElem pos
      obtain ⟨queue, pkg, item⟩ := (queue_head h.columns room head).2 src fromId
      obtain ⟨_, more, previous, next, processed, smaller⟩ :=
        process_head h domain stop head done fromId (children src) (fun _ => Iff.rfl)
      rw [queue, pkg, item]
      rw [queue] at next
      exact ih next (head + 1) processed (by omega)
    · rename_i exit
      exact ⟨ids, parents, h, queue_complete h domain head done exit⟩

noncomputable def fuelChildren (f : Nat) (parent : UInt64) : List DefinitionId → Bfs → Option Bfs
  | [], b => some b
  | child :: rest, b => do
    let result ← «enqueue$fuel» f b child.pkg child.item parent
    fuelChildren f parent rest result.2

theorem children_ready (stop : FindResume) (parent : UInt64) (children : List DefinitionId) (b : Bfs) :
    Sufficient (fun f => fuelChildren f parent children b) (runChildren stop b parent children) := by
  induction children generalizing b with
  | nil => exact ⟨0, fun _ _ => rfl⟩
  | cons child rest ih =>
    obtain ⟨start, visit⟩ := (emitted_enqueue stop b child parent).2
    obtain ⟨later, tail⟩ := ih (runEnqueue stop b child parent).2
    refine ⟨start + later, ?_⟩
    intro f enough
    have found := visit f (by omega)
    simp only [fuelChildren, found, Option.bind_eq_bind, Option.bind_some]
    exact tail f (by omega)

noncomputable def fuelQueue (f : Nat) (children : Children) : Nat → UInt64 → Bfs → Option Bfs
  | 0, _, b => some b
  | k + 1, head, b => do
    if head < b.q.size.toUInt64 then
      let i := at_c b.q head
      let src := DefinitionId.mk (at_c b.par_pkg i) (at_c b.par_item i)
      let next ← fuelChildren f i (children src) b
      fuelQueue f children k (head + 1) next
    else return b

theorem queue_ready (stop : FindResume) (children : Children) (rounds : Nat) (head : UInt64) (b : Bfs) :
    Sufficient (fun f => fuelQueue f children rounds head b)
      (visitQueue stop children rounds head b) := by
  induction rounds generalizing head b with
  | zero => exact ⟨0, fun _ _ => rfl⟩
  | succ k ih =>
    by_cases live : head < b.q.size.toUInt64
    · let i := at_c b.q head
      let src := DefinitionId.mk (at_c b.par_pkg i) (at_c b.par_item i)
      obtain ⟨start, visit⟩ := children_ready stop i (children src) b
      obtain ⟨later, tail⟩ := ih (head + 1) (runChildren stop b i (children src))
      refine ⟨start + later, ?_⟩
      intro f enough
      have found := visit f (by omega)
      simp only [fuelQueue, visitQueue, live, ↓reduceIte, Option.bind_eq_bind]
      dsimp only at found
      erw [found]
      exact tail f (by omega)
    · refine ⟨0, ?_⟩
      intro f _
      simp only [fuelQueue, visitQueue, live, ↓reduceIte]
      rfl

theorem enqueue_closure (children : Children) (root : DefinitionId)
    (domain : GraphDomain (childStep children) root) (stop : FindResume) (b : Bfs)
    (rounds : Nat) (enough : domain.keys.length < rounds) :
    let initial := (runEnqueue stop (bfs_clear b).2 root GATE_NONE).2
    let result := visitQueue stop children rounds 0 initial
    Sufficient (fun f => do
      let first ← «enqueue$fuel» f (bfs_clear b).2 root.pkg root.item GATE_NONE
      fuelQueue f children rounds 0 first.2) result ∧
    ∃ ids parents, QueueColumns result ids parents ∧ ids.Nodup ∧
      (∀ i p, parents[i]? = some p → (i = 0 ∧ p = GATE_NONE) ∨ p.toNat < i) ∧
      ∀ key, key ∈ ids ↔ ReachableId (childStep children) root key := by
  constructor
  · obtain ⟨initial, visit⟩ := (emitted_enqueue stop (bfs_clear b).2 root GATE_NONE).2
    obtain ⟨later, run⟩ := queue_ready stop children rounds 0
      (runEnqueue stop (bfs_clear b).2 root GATE_NONE).2
    refine ⟨initial + later, ?_⟩
    intro f enough
    have found := visit f (by omega)
    simp only [found, Option.bind_eq_bind, Option.bind_some]
    exact run f (by omega)
  have start := root_visit stop (childStep children) root b
  obtain ⟨ids, parents, final, allKeys⟩ := visit_closure start domain stop 0
    (by intro i lt; simp at lt) rounds (by simpa)
  obtain ⟨unique, _, _, order⟩ := discovery_order final.tree
  exact ⟨ids, parents, final.columns, unique, order, allKeys⟩

def graphTarget : GraphEdge → Option DefinitionId
  | .call callee => some callee
  | .handler _ handler => some handler
  | .unresolved _ => none

def graphChildren (nodes : List NodeRow) (src : DefinitionId) : List DefinitionId :=
  match nodes.find? (fun n => sameDefinition src n.id) with
  | none => []
  | some row => row.edges.filterMap graphTarget

def graphTargets (nodes : List NodeRow) : List DefinitionId :=
  nodes.flatMap (fun row => row.edges.filterMap graphTarget)

def graphDomain (nodes : List NodeRow) (root : DefinitionId)
    (room : (graphTargets nodes).length < GATE_NONE.toNat) :
    GraphDomain (childStep (graphChildren nodes)) root where
  keys := root :: graphTargets nodes
  start := by simp
  target := by
    intro src dst link
    unfold childStep graphChildren at link
    split at link
    · contradiction
    · rename_i row first
      exact List.mem_cons_of_mem _ (List.mem_flatMap.mpr ⟨row, List.mem_of_find?_eq_some first, link⟩)
  room := room

theorem graph_visits (nodes : List NodeRow) (root : DefinitionId)
    (room : (graphTargets nodes).length < GATE_NONE.toNat)
    (stop : FindResume) (b : Bfs) :
    let rounds := (graphDomain nodes root room).keys.length + 1
    let initial := (runEnqueue stop (bfs_clear b).2 root GATE_NONE).2
    let result := visitQueue stop (graphChildren nodes) rounds 0 initial
    Sufficient (fun f => do
      let first ← «enqueue$fuel» f (bfs_clear b).2 root.pkg root.item GATE_NONE
      fuelQueue f (graphChildren nodes) rounds 0 first.2) result ∧
    ∃ ids parents, QueueColumns result ids parents ∧ ids.Nodup ∧
      (∀ i p, parents[i]? = some p → (i = 0 ∧ p = GATE_NONE) ∨ p.toNat < i) ∧
      ∀ key, key ∈ ids ↔ ReachableId (childStep (graphChildren nodes)) root key :=
  enqueue_closure _ root (graphDomain nodes root room) stop b _ (Nat.lt_succ_self _)

open ForgeHost

-- After k iterations both outside intervals are final. The middle
-- interval still holds its original contents.
structure Reversing (original current : Words) (k : Nat) : Prop where
  size : current.size = original.size
  atIndex : ∀ i < original.size, current[i]? =
    original[if i < k ∨ original.size - 1 - i < k then original.size - 1 - i else i]?

def swapEnds (current : Words) (k n : UInt64) : Words :=
  let j := n - 1 - k
  (current.setIfInBounds k.toNat (at_c current j)).setIfInBounds j.toNat (at_c current k)

theorem swap_ends {original current : Words} {k n : UInt64}
    (h : Reversing original current k.toNat) (size : n.toNat = original.size)
    (room : k.toNat < original.size / 2) :
    Reversing original (swapEnds current k n) (k.toNat + 1) := by
  let j := n - 1 - k
  have right : j.toNat = original.size - 1 - k.toNat := by
    have base : (n - 1).toNat = original.size - 1 := by
      rw [UInt64.toNat_sub_of_le _ _ (by rw [UInt64.le_iff_toNat_le, UInt64.toNat_one]; omega),
        size, UInt64.toNat_one]
    unfold j
    rw [UInt64.toNat_sub_of_le _ _ (by rw [UInt64.le_iff_toNat_le]; omega), base]
  have old := h.size
  have lo : k.toNat < original.size := by omega
  have hi : j.toNat < original.size := by omega
  have leftValue : at_c current k = original[k.toNat] := by
    apply word_present
    rw [h.atIndex _ lo, ite_eq_right (by omega), Array.getElem?_eq_getElem lo]
  have rightValue : at_c current j = original[j.toNat] := by
    apply word_present
    rw [h.atIndex _ hi, ite_eq_right (by omega), Array.getElem?_eq_getElem hi]
  constructor
  · simp [swapEnds, old]
  · intro i bound
    dsimp only [swapEnds]
    by_cases back : i = j.toNat
    · subst i
      rw [Array.getElem?_setIfInBounds_self_of_lt (by simpa [old] using hi), leftValue,
        ite_eq_left (by omega), show original.size - 1 - j.toNat = k.toNat by omega,
        Array.getElem?_eq_getElem lo]
    rw [Array.getElem?_setIfInBounds_ne (Ne.symm back)]
    by_cases front : i = k.toNat
    · subst i
      rw [Array.getElem?_setIfInBounds_self_of_lt (by omega), rightValue,
        ite_eq_left (by omega), ← right, Array.getElem?_eq_getElem hi]
    rw [Array.getElem?_setIfInBounds_ne (Ne.symm front), h.atIndex _ bound]
    split <;> split <;> first | rfl | omega

theorem reversal_done {original current : Words} (h : Reversing original current (original.size / 2)) :
    current = original.reverse := by
  apply Array.ext
  · simp [h.size]
  · intro i hi hj
    have bound : i < original.size := by simpa using hj
    have atIndex := h.atIndex i bound
    rw [← Option.some.injEq, ← Array.getElem?_eq_getElem hi, ← Array.getElem?_eq_getElem hj,
      atIndex, Array.getElem?_reverse bound]
    split
    · rfl
    · rw [show original.size - 1 - i = i by omega]

abbrev ReverseResume := UInt64 → UInt64 → UInt64 → Words → Unit × Words

def runReverse (stop : ReverseResume) : Nat → ReverseResume
  | 0 => stop
  | k + 1 =>
    let step := «open_$block_reverse_2» («open_$block_reverse_4» (runReverse stop k))
    «open_$block_reverse_1» step «open_$block_reverse_3»

abbrev reverseStride : Nat := 3
abbrev reverseExit : Nat := 2

theorem reverse_loop (stop : ReverseResume) (original : Words) (r : Nat) (i limit n : UInt64)
    (current : Words) (h : Reversing original current i.toNat)
    (size : n.toNat = original.size) (midpoint : limit.toNat = original.size / 2)
    (room : i.toNat + r = limit.toNat) :
    runReverse stop (r + 1) i limit n current = ((), original.reverse) ∧
    Sufficient (fun f => «$block_reverse_1$fuel» f i limit n current) ((), original.reverse) := by
  induction r generalizing i current with
  | zero =>
    have last : ¬ i < limit := by rw [UInt64.lt_iff_toNat_lt]; omega
    rw [show i.toNat = original.size / 2 by omega] at h
    rw [reversal_done h]
    constructor
    · simp only [runReverse, «open_$block_reverse_1», «open_$block_reverse_3», Id.run, pure,
        last, decide_false, Bool.false_eq_true, ↓reduceIte]
    · refine ⟨reverseExit, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel enough]
      simp only [«$block_reverse_1$fuel», «$block_reverse_3$fuel», last, decide_false,
        Bool.false_eq_true, ↓reduceIte]
      rfl
  | succ r ih =>
    have more : i < limit := by rw [UInt64.lt_iff_toNat_lt]; omega
    obtain ⟨next, cost, fuel⟩ := ih (i + 1) (swapEnds current i n)
      (by rw [index_next more]; exact swap_ends h size (by omega)) (by rw [index_next more]; omega)
    constructor
    · rw [runReverse]
      simp only [«open_$block_reverse_1», «open_$block_reverse_2», «open_$block_reverse_4»,
        Id.run, pure, more, decide_true, ↓reduceIte]
      exact next
    · refine ⟨cost + reverseStride, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel (show reverseStride ≤ f by omega)]
      simp only [«$block_reverse_1$fuel», «$block_reverse_2$fuel», «$block_reverse_4$fuel»,
        more, decide_true, ↓reduceIte]
      exact fuel _ (by omega)

def reverseWords (stop : ReverseResume) (a : Words) : Unit × Words :=
  open_reverse («open_$block_reverse_0» (runReverse stop (a.size / 2 + 1))) a

abbrev reverseEntry : Nat := 2

theorem emitted_reverse (stop : ReverseResume) (a : Words) (fits : a.size < 2^64) :
    reverseWords stop a = ((), a.reverse) ∧
    Sufficient (fun f => «reverse$fuel» f a) ((), a.reverse) := by
  have size : a.size.toUInt64.toNat = a.size := Nat.mod_eq_of_lt fits
  have mid : (a.size.toUInt64 / 2).toNat = a.size / 2 := by rw [UInt64.toNat_div, size]; rfl
  obtain ⟨next, cost, fuel⟩ := reverse_loop stop a (a.size / 2) 0 (a.size.toUInt64 / 2)
    a.size.toUInt64 a ⟨rfl, by simp⟩ size mid (by simp [mid])
  constructor
  · exact next
  · refine ⟨cost + reverseEntry, ?_⟩
    intro f enough
    rw [← Nat.sub_add_cancel (show reverseEntry ≤ f by omega)]
    simp only [«reverse$fuel», «$block_reverse_0$fuel»]
    exact fuel _ (by omega)

inductive Walk (edge : GraphStep) (root : DefinitionId) : DefinitionId → List DefinitionId → Prop where
  | start : Walk edge root root [root]
  | step {src dst trail} : Walk edge root src trail → edge src dst → Walk edge root dst (trail ++ [dst])

inductive RecordedPath (ids : List DefinitionId) (parents : List UInt64) :
    UInt64 → List DefinitionId → Prop where
  | stop : RecordedPath ids parents GATE_NONE []
  | visit {i p d rest} :
      i ≠ GATE_NONE → ids[i.toNat]? = some d → parents[i.toNat]? = some p →
      RecordedPath ids parents p rest → RecordedPath ids parents i (d :: rest)

theorem keep_path {ids : List DefinitionId} {parents : List UInt64} {i : UInt64}
    {trail : List DefinitionId} (path : RecordedPath ids parents i trail)
    (key : DefinitionId) (parent : UInt64) :
    RecordedPath (ids ++ [key]) (parents ++ [parent]) i trail := by
  induction path with
  | stop => exact .stop
  | visit real idAt parentAt _ ih =>
    refine .visit real ?_ ?_ ih
    · rwa [List.getElem?_append_left (List.getElem?_eq_some_iff.mp idAt).choose]
    · rwa [List.getElem?_append_left (List.getElem?_eq_some_iff.mp parentAt).choose]

theorem discovery_path {edge : GraphStep} {root key : DefinitionId}
    {ids : List DefinitionId} {parents : List UInt64}
    (tree : Discovery edge root ids parents) (room : ids.length ≤ GATE_NONE.toNat)
    {i : UInt64} (found : ids[i.toNat]? = some key) :
    ∃ trail, Walk edge root key trail ∧ RecordedPath ids parents i trail.reverse ∧
      trail.length ≤ i.toNat + 1 := by
  have before := (List.getElem?_eq_some_iff.mp found).choose
  have real : i ≠ GATE_NONE := by intro eq; subst i; omega
  induction tree generalizing key i with
  | start =>
    simp only [List.length_singleton] at before
    have zero : i.toNat = 0 := by omega
    simp [zero] at found
    subst key
    exact ⟨[root], .start, .visit real (by simp [zero]) (by simp [zero]) .stop, by simp⟩
  | @step ids parents parent src dst prev fromId link _ ih =>
    simp only [List.length_append, List.length_singleton] at room before
    by_cases old : i.toNat < ids.length
    · rw [List.getElem?_append_left old] at found
      obtain ⟨trail, walk, path, len⟩ := ih (by omega) found old real
      exact ⟨trail, walk, keep_path path dst parent, len⟩
    · have last : i.toNat = ids.length := by omega
      have count := (discovery_order prev).2.1
      have p := (List.getElem?_eq_some_iff.mp fromId).choose
      obtain ⟨trail, walk, path, len⟩ := ih (by omega) fromId p (by intro eq; subst parent; omega)
      have atEnd : (parents ++ [parent])[i.toNat]? = some parent := by
        rw [List.getElem?_append_right (by omega)]
        simp [last, count]
      have same : dst = key := by
        rw [List.getElem?_append_right (by omega)] at found
        simpa [last] using found
      subst key
      refine ⟨trail ++ [dst], .step walk link, ?_, by simp; omega⟩
      rw [List.reverse_append]
      exact .visit real found atEnd (keep_path path dst parent)

abbrev PathResume := UInt64 → Words → Words → Words → Words → Words → Unit × Words × Words

structure PathStops where
  path : PathResume
  reverse : ReverseResume

def runPath (z : PathStops) : Nat → PathResume
  | 0 => z.path
  | r + 1 =>
    let finish := «open_$block_build_path_3» («open_$block_build_path_2» (reverseWords z.reverse))
    let visit := «open_$block_build_path_4» («open_$block_build_path_5» (runPath z r))
    «open_$block_build_path_1» finish visit

abbrev pathStride : Nat := 3
abbrev pathExit : Nat := 3

def reversePath (pp pi : Words) (trail : List DefinitionId) : Unit × Words × Words :=
  ((), (pp ++ (trail.map (·.pkg)).toArray).reverse, (pi ++ (trail.map (·.item)).toArray).reverse)

theorem path_loop {b : Bfs} {ids : List DefinitionId} {parents : List UInt64}
    (columns : QueueColumns b ids parents) (z : PathStops)
    {i : UInt64} {trail : List DefinitionId} (path : RecordedPath ids parents i trail)
    (pp pi : Words) (r : Nat) (room : trail.length < r)
    (pkgSize : pp.size + trail.length < 2^64) (itemSize : pi.size + trail.length < 2^64) :
    runPath z r i b.par_item b.par_parent b.par_pkg pi pp = reversePath pp pi trail ∧
    Sufficient (fun f => «$block_build_path_1$fuel» f i b.par_item b.par_parent b.par_pkg pi pp)
      (reversePath pp pi trail) := by
  induction path generalizing pp pi r with
  | stop =>
    obtain ⟨p, hp⟩ := Nat.exists_eq_succ_of_ne_zero (show r ≠ 0 by omega)
    obtain ⟨runP, costP, fuelP⟩ := emitted_reverse z.reverse pp (by simpa using pkgSize)
    obtain ⟨runI, costI, fuelI⟩ := emitted_reverse z.reverse pi (by simpa using itemSize)
    simp only [reversePath, List.map_nil, Array.append_empty]
    constructor
    · rw [hp, runPath]
      simp only [«open_$block_build_path_1», «open_$block_build_path_3», «open_$block_build_path_2»,
        Id.run, pure, GATE_NONE, runP, runI]
      rfl
    · refine ⟨costP + costI + pathExit, ?_⟩
      intro f enough
      let spare := f - pathExit
      have total : f = spare + pathExit := by unfold spare; omega
      have pRun := fuelP spare (by unfold spare; omega)
      have iRun := fuelI spare (by unfold spare; omega)
      rw [total]
      simp only [«$block_build_path_1$fuel», «$block_build_path_3$fuel», «$block_build_path_2$fuel»,
        GATE_NONE, pRun, iRun, Option.bind_eq_bind, Option.bind_some]
      rfl
  | @visit i p d rest real idAt parentAt _ ih =>
    obtain ⟨pops, eq⟩ := Nat.exists_eq_succ_of_ne_zero (show r ≠ 0 by omega)
    have pkg : at_c b.par_pkg i = d.pkg := by apply word_present; simp [columns.packages, idAt]
    have item : at_c b.par_item i = d.item := by apply word_present; simp [columns.items, idAt]
    have parent : at_c b.par_parent i = p := by apply word_present; simp [columns.ancestors, parentAt]
    simp only [List.length_cons] at room pkgSize itemSize
    obtain ⟨next, cost, fuel⟩ := ih (pp.push d.pkg) (pi.push d.item) pops
      (by omega) (by rw [Array.size_push]; omega) (by rw [Array.size_push]; omega)
    have pathEq : reversePath pp pi (d :: rest) = reversePath (pp.push d.pkg) (pi.push d.item) rest := by
      simp only [reversePath, List.map_cons, Array.push_eq_append, Array.append_assoc, ← List.toArray_cons]
    rw [pathEq]
    constructor
    · rw [eq, runPath]
      simp only [«open_$block_build_path_1», «open_$block_build_path_4», «open_$block_build_path_5»,
        Id.run, pure, beq_iff_eq, pkg, item, parent]
      split
      · rename_i same; exact (real same).elim
      exact next
    · refine ⟨cost + pathStride, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel (show pathStride ≤ f by omega)]
      simp only [«$block_build_path_1$fuel», «$block_build_path_4$fuel», «$block_build_path_5$fuel»,
        beq_iff_eq, pkg, item, parent]
      split
      · rename_i same; exact (real same).elim
      exact fuel _ (by omega)

def pathWords (z : PathStops) (b : Bfs) (i : UInt64) : Unit × Words × Words :=
  open_build_path («open_$block_build_path_0» (runPath z (b.par_pkg.size + 1)))
    b.par_pkg b.par_item b.par_parent i b.pp b.pi

def pathColumns (trail : List DefinitionId) : Unit × Words × Words :=
  ((), (trail.map (·.pkg)).toArray, (trail.map (·.item)).toArray)

abbrev pathEntry : Nat := 2

theorem emitted_path {edge : GraphStep} {root : DefinitionId} {b : Bfs}
    {ids : List DefinitionId} {parents : List UInt64} (h : Visited edge root b ids parents)
    (room : ids.length ≤ GATE_NONE.toNat) (z : PathStops) {key : DefinitionId} {i : UInt64}
    (found : ids[i.toNat]? = some key) :
    ∃ trail, Walk edge root key trail ∧ RecordedPath ids parents i trail.reverse ∧
      trail.length ≤ i.toNat + 1 ∧ pathWords z b i = pathColumns trail ∧
      Sufficient (fun f => «build_path$fuel» f b.par_pkg b.par_item b.par_parent i b.pp b.pi)
        (pathColumns trail) := by
  obtain ⟨trail, walk, path, bound⟩ := discovery_path h.tree room found
  have size : b.par_pkg.size = ids.length := by simp [h.columns.packages]
  have length := (List.getElem?_eq_some_iff.mp found).choose
  have fits := UInt64.toNat_lt GATE_NONE
  obtain ⟨run, cost, fuel⟩ := path_loop h.columns z path #[] #[] (b.par_pkg.size + 1)
    (by rw [List.length_reverse]; omega)
    (by simp only [List.length_reverse, Array.size_empty]; omega)
    (by simp only [List.length_reverse, Array.size_empty]; omega)
  have cols : reversePath #[] #[] trail.reverse = pathColumns trail := by
    simp [reversePath, pathColumns, List.map_reverse]
  rw [cols] at run fuel
  refine ⟨trail, walk, path, bound, run, cost + pathEntry, ?_⟩
  intro f enough
  rw [← Nat.sub_add_cancel (show pathEntry ≤ f by omega)]
  simp only [«build_path$fuel», «$block_build_path_0$fuel»]
  exact fuel _ (by omega)

theorem queue_witnesses (children : Children) (root : DefinitionId)
    (domain : GraphDomain (childStep children) root) (stop : FindResume) (z : PathStops)
    (b : Bfs) (rounds : Nat) (enough : domain.keys.length < rounds) :
    let initial := (runEnqueue stop (bfs_clear b).2 root GATE_NONE).2
    let result := visitQueue stop children rounds 0 initial
    ∃ ids parents, Visited (childStep children) root result ids parents ∧
      ∀ key, ReachableId (childStep children) root key ↔
        ∃ i trail, ids[UInt64.toNat i]? = some key ∧
          Walk (childStep children) root key trail ∧
          RecordedPath ids parents i trail.reverse ∧
          trail.length ≤ i.toNat + 1 ∧ pathWords z result i = pathColumns trail ∧
          Sufficient (fun f => «build_path$fuel» f result.par_pkg result.par_item result.par_parent
            i result.pp result.pi) (pathColumns trail) := by
  have start := root_visit stop (childStep children) root b
  obtain ⟨ids, parents, final, allKeys⟩ := visit_closure start domain stop 0
    (by intro i lt; simp at lt) rounds (by simpa)
  have room := Nat.le_trans (discovery_bound final.tree domain) domain.room
  refine ⟨ids, parents, final, ?_⟩
  intro key
  rw [← allKeys]
  constructor
  · intro member
    obtain ⟨j, found⟩ := List.mem_iff_getElem?.mp member
    have fits := UInt64.toNat_lt GATE_NONE
    have lt := (List.getElem?_eq_some_iff.mp found).choose
    have index : j.toUInt64.toNat = j := Nat.mod_eq_of_lt (show j < 2^64 by omega)
    rw [← index] at found
    obtain ⟨trail, trace⟩ := emitted_path final room z found
    exact ⟨j.toUInt64, trail, found, trace⟩
  · rintro ⟨_, _, found, _⟩
    exact List.mem_of_getElem? found

open ForgeHost

abbrev CopyWitness := UInt64 → UInt64 → Words → Words → Reqs → Unit × Reqs
abbrev ScanWitness := UInt64 → UInt64 → UInt64 → Words → Words → Reqs → Unit × Reqs

structure WitnessStops where
  copy : CopyWitness
  scan : ScanWitness

def copyIntoReqs (stop : CopyWitness) : Nat → CopyWitness
  | 0 => stop
  | k + 1 =>
    let next := «open_$block_add_req_10» («open_$block_add_req_12» (copyIntoReqs stop k))
    «open_$block_add_req_9» next «open_$block_add_req_11»

def copyColumns (r : Reqs) (path : List DefinitionId) : Reqs :=
  { r with
    path_pkg := r.path_pkg ++ (path.map (·.pkg)).toArray
    path_item := r.path_item ++ (path.map (·.item)).toArray }

abbrev witnessStride : Nat := 3
abbrev witnessExit : Nat := 2

theorem copy_witness (stop : CopyWitness) (pp pi : Words)
    (trail : List DefinitionId) (i n : UInt64) (r : Reqs)
    (left : Segment pp i.toNat (trail.map (·.pkg))) (right : Segment pi i.toNat (trail.map (·.item)))
    (room : i.toNat + trail.length = n.toNat) :
    copyIntoReqs stop (trail.length + 1) i n pi pp r = ((), copyColumns r trail) ∧
    Sufficient (fun f => «$block_add_req_9$fuel» f i n pi pp r) ((), copyColumns r trail) := by
  induction trail generalizing i r with
  | nil =>
    have last : ¬ i < n := by simp [UInt64.lt_iff_toNat_lt, ← room]
    simp only [copyColumns, List.map_nil, Array.append_empty]
    constructor
    · simp only [List.length_nil, copyIntoReqs, «open_$block_add_req_9», «open_$block_add_req_11»,
        Id.run, pure, last, decide_false, Bool.false_eq_true, ↓reduceIte]
    · refine ⟨witnessExit, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel enough]
      simp only [«$block_add_req_9$fuel», «$block_add_req_11$fuel»,
        last, decide_false, Bool.false_eq_true, ↓reduceIte]
      rfl
  | cons d rest ih =>
    simp only [List.length_cons] at room
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have pkg : at_c pp i = d.pkg := segment_head left
    have item : at_c pi i = d.item := segment_head right
    let updated := { r with path_pkg := r.path_pkg.push d.pkg, path_item := r.path_item.push d.item }
    obtain ⟨next, cost, fuel⟩ := ih (i + 1) updated (segment_tail left).1
      (segment_tail right).1 (by rw [index_next more]; omega)
    have cols : copyColumns r (d :: rest) = copyColumns updated rest := by
      simp only [copyColumns, updated, List.map_cons, Array.push_eq_append, Array.append_assoc,
        ← List.toArray_cons]
    rw [cols]
    constructor
    · rw [List.length_cons, copyIntoReqs]
      simp only [«open_$block_add_req_9», «open_$block_add_req_10», «open_$block_add_req_12»,
        Id.run, pure, more, decide_true, ↓reduceIte, pkg, item]
      exact next
    · refine ⟨cost + witnessStride, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel (show witnessStride ≤ f by omega)]
      simp only [«$block_add_req_9$fuel», «$block_add_req_10$fuel», «$block_add_req_12$fuel»,
        more, decide_true, ↓reduceIte, pkg, item]
      exact fuel _ (by omega)

def scanWitness (z : WitnessStops) : Nat → ScanWitness
  | 0 => z.scan
  | k + 1 =>
    let next := «open_$block_add_req_6» («open_$block_add_req_8» (scanWitness z k))
    let check := «open_$block_add_req_2» «open_$block_add_req_4» («open_$block_add_req_5» next)
    let copy : CopyWitness := fun i n => copyIntoReqs z.copy (n.toNat + 1) i n
    «open_$block_add_req_1» check («open_$block_add_req_3» copy)

def addWitness (r : Reqs) (auth : UInt64) (trail : List DefinitionId) : Reqs :=
  copyColumns { r with
    auth := r.auth.push auth
    pa := r.pa.push r.path_pkg.size.toUInt64
    pn := r.pn.push trail.length.toUInt64 } trail

def rememberWitness (r : Reqs) (auth : UInt64) (trail : List DefinitionId) : Reqs :=
  if auth ∈ r.auth.toList then r else addWitness r auth trail

def runAdd (z : WitnessStops) (r : Reqs) (auth : UInt64) (pp pi : Words) : Unit × Reqs :=
  open_add_req («open_$block_add_req_0» (scanWitness z (r.auth.size + 1))) r auth pp pi

abbrev scanWitnessStride : Nat := 5
abbrev scanWitnessExit : Nat := 2
abbrev scanWitnessFound : Nat := 3

theorem scan_witness (z : WitnessStops) (r : Reqs) (auth : UInt64) (trail : List DefinitionId)
    (fits : trail.length < 2^64) (keys : List UInt64) (i n : UInt64)
    (ids : Segment r.auth i.toNat keys) (room : i.toNat + keys.length = n.toNat) :
    let pp := (trail.map (·.pkg)).toArray
    let pi := (trail.map (·.item)).toArray
    let result := if auth ∈ keys then r else addWitness r auth trail
    scanWitness z (keys.length + 1) i n auth pi pp r = ((), result) ∧
    Sufficient (fun f => «$block_add_req_1$fuel» f i n auth pi pp r) ((), result) := by
  induction keys generalizing i with
  | nil =>
    have last : ¬ i < n := by simp [UInt64.lt_iff_toNat_lt, ← room]
    have size : trail.length.toUInt64.toNat = trail.length := Nat.mod_eq_of_lt fits
    obtain ⟨copy, cost, fuel⟩ := copy_witness z.copy (trail.map (·.pkg)).toArray
      (trail.map (·.item)).toArray trail 0 trail.length.toUInt64
      { r with
        auth := r.auth.push auth
        pa := r.pa.push r.path_pkg.size.toUInt64
        pn := r.pn.push trail.length.toUInt64 } ⟨by simpa, [], [], by simp, rfl⟩
      ⟨by simpa, [], [], by simp, rfl⟩ (by simp [size])
    simp only [List.not_mem_nil, ↓reduceIte]
    constructor
    · rw [List.length_nil, scanWitness]
      simp only [«open_$block_add_req_1», «open_$block_add_req_3», Id.run, pure, last, decide_false,
        Bool.false_eq_true, ↓reduceIte, List.size_toArray, List.length_map, size]
      exact copy
    · refine ⟨cost + scanWitnessExit, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel (show scanWitnessExit ≤ f by omega)]
      simp only [«$block_add_req_1$fuel», «$block_add_req_3$fuel», last, decide_false,
        Bool.false_eq_true, ↓reduceIte, List.size_toArray, List.length_map]
      exact fuel _ (by omega)
  | cons key rest ih =>
    simp only [List.length_cons] at room
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have read : at_c r.auth i = key := segment_head ids
    by_cases hit : key = auth
    · subst auth
      simp only [List.mem_cons, eq_self, true_or, ↓reduceIte]
      constructor
      · rw [List.length_cons, scanWitness]
        simp only [«open_$block_add_req_1», «open_$block_add_req_2», «open_$block_add_req_4»,
          Id.run, pure, more, decide_true, ↓reduceIte, read, beq_self_eq_true]
      · refine ⟨scanWitnessFound, ?_⟩
        intro f enough
        rw [← Nat.sub_add_cancel enough]
        simp only [«$block_add_req_1$fuel», «$block_add_req_2$fuel», «$block_add_req_4$fuel»,
          more, decide_true, ↓reduceIte, read, beq_self_eq_true]
        rfl
    · obtain ⟨next, cost, fuel⟩ := ih (i + 1) (segment_tail ids).1 (by rw [index_next more]; omega)
      simp only [List.mem_cons, Ne.symm hit, false_or]
      constructor
      · rw [List.length_cons, scanWitness]
        simp only [«open_$block_add_req_1», «open_$block_add_req_2», «open_$block_add_req_5»,
          «open_$block_add_req_6», «open_$block_add_req_8», Id.run, pure, more, decide_true,
          ↓reduceIte, read, beq_iff_eq, hit]
        exact next
      · refine ⟨cost + scanWitnessStride, ?_⟩
        intro f enough
        rw [← Nat.sub_add_cancel (show scanWitnessStride ≤ f by omega)]
        simp only [«$block_add_req_1$fuel», «$block_add_req_2$fuel», «$block_add_req_5$fuel»,
          «$block_add_req_6$fuel», «$block_add_req_8$fuel», more, decide_true, ↓reduceIte,
          read, beq_iff_eq, hit]
        exact fuel _ (by omega)

abbrev witnessEntry : Nat := 2

theorem emitted_add (z : WitnessStops) (r : Reqs) (auth : UInt64) (trail : List DefinitionId)
    (fits : trail.length < 2^64) (rows : r.auth.size < 2^64) :
    let pp := (trail.map (·.pkg)).toArray
    let pi := (trail.map (·.item)).toArray
    runAdd z r auth pp pi = ((), rememberWitness r auth trail) ∧
    Sufficient (fun f => «add_req$fuel» f r auth pp pi) ((), rememberWitness r auth trail) := by
  obtain ⟨run, cost, fuel⟩ := scan_witness z r auth trail fits r.auth.toList 0 r.auth.size.toUInt64
    ⟨rows, [], [], by simp, rfl⟩ (by simp; exact (Nat.mod_eq_of_lt rows).symm)
  rw [Array.length_toList] at run
  constructor
  · exact run
  · refine ⟨cost + witnessEntry, ?_⟩
    intro f enough
    rw [← Nat.sub_add_cancel (show witnessEntry ≤ f by omega)]
    simp only [«add_req$fuel», «$block_add_req_0$fuel»]
    exact fuel _ (by omega)

theorem witness_size (r : Reqs) (auth : UInt64) (trail : List DefinitionId) :
    (rememberWitness r auth trail).auth.size ≤ r.auth.size + 1 ∧
    (rememberWitness r auth trail).path_pkg.size ≤ r.path_pkg.size + trail.length := by
  unfold rememberWitness
  split <;> simp [addWitness, copyColumns]

theorem witness_member (r : Reqs) (auth : UInt64) (trail : List DefinitionId) (a : UInt64) :
    a ∈ (rememberWitness r auth trail).auth.toList ↔ a ∈ r.auth.toList ∨ a = auth := by
  unfold rememberWitness
  split
  · rename_i old
    exact ⟨Or.inl, fun h => h.elim id (fun eq => eq.symm ▸ old)⟩
  · simp [addWitness, copyColumns]

def rememberAll (r : Reqs) (trail : List DefinitionId) (auths : List UInt64) : Reqs :=
  auths.foldl (fun state a => rememberWitness state a trail) r

theorem collected_member (r : Reqs) (trail : List DefinitionId) (auths : List UInt64) (a : UInt64) :
    a ∈ (rememberAll r trail auths).auth.toList ↔ a ∈ r.auth.toList ∨ a ∈ auths := by
  induction auths generalizing r with
  | nil => simp [rememberAll]
  | cons auth rest ih =>
    change a ∈ (rememberAll (rememberWitness r auth trail) trail rest).auth.toList ↔ _
    rw [ih, witness_member, List.mem_cons, or_assoc]

abbrev RuleScan := UInt64 → UInt64 → UInt64 → Words → Words → Words → Reqs → Bool × Reqs

structure RuleStops where
  find : FindResume
  witnesses : WitnessStops
  scan : RuleScan

def collectRule (z : RuleStops) : Nat → RuleScan
  | 0 => z.scan
  | k + 1 =>
    let step := «open_$block_add_rule_6» (runAdd z.witnesses)
      («open_$block_add_rule_8» (collectRule z k))
    «open_$block_add_rule_5» step «open_$block_add_rule_7»

abbrev collectStride : Nat := 3
abbrev collectExit : Nat := 2

theorem collect_rule (z : RuleStops) (g : Words) (trail : List DefinitionId)
    (fits : trail.length < 2^64) (auths : List UInt64) (i n pos : UInt64) (r : Reqs)
    (input : Segment g pos.toNat auths) (room : i.toNat + auths.length = n.toNat)
    (rows : r.auth.size + auths.length < 2^64) :
    let pp := (trail.map (·.pkg)).toArray
    let pi := (trail.map (·.item)).toArray
    collectRule z (auths.length + 1) i n pos g pi pp r = (true, rememberAll r trail auths) ∧
    Sufficient (fun f => «$block_add_rule_5$fuel» f i n pos g pi pp r)
      (true, rememberAll r trail auths) := by
  induction auths generalizing i pos r with
  | nil =>
    have last : ¬ i < n := by simp [UInt64.lt_iff_toNat_lt, ← room]
    constructor
    · rw [List.length_nil, collectRule]
      simp only [«open_$block_add_rule_5», «open_$block_add_rule_7», Id.run, pure, last,
        decide_false, Bool.false_eq_true, ↓reduceIte]
      rfl
    · refine ⟨collectExit, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel enough]
      simp only [«$block_add_rule_5$fuel», «$block_add_rule_7$fuel», last, decide_false,
        Bool.false_eq_true, ↓reduceIte]
      rfl
  | cons auth rest ih =>
    simp only [List.length_cons] at room rows
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have read := segment_head input
    have bound := (witness_size r auth trail).1
    obtain ⟨add, start, visit⟩ := emitted_add z.witnesses r auth trail fits (by omega)
    obtain ⟨next, cost, fuel⟩ := ih (i + 1) (pos + 1) (rememberWitness r auth trail)
      (segment_tail input).1 (by rw [index_next more]; omega) (by omega)
    constructor
    · rw [List.length_cons, collectRule]
      simp only [«open_$block_add_rule_5», «open_$block_add_rule_6», «open_$block_add_rule_8»,
        Id.run, pure, more, decide_true, ↓reduceIte, read, add]
      exact next
    · refine ⟨start + cost + collectStride, ?_⟩
      intro f enough
      let spare := f - collectStride
      have total : f = spare + collectStride := by unfold spare; omega
      have found := visit (spare + 1) (by unfold spare; omega)
      rw [total]
      simp only [«$block_add_rule_5$fuel», «$block_add_rule_6$fuel», «$block_add_rule_8$fuel»,
        more, decide_true, ↓reduceIte, read, found, Option.bind_eq_bind, Option.bind_some]
      exact fuel spare (by unfold spare; omega)

def runRule (z : RuleStops) (g : Words) (gi : GraphIdx) (key : DefinitionId)
    (pp pi : Words) (r : Reqs) : Bool × Reqs :=
  let search := fun packages items pkg item => findDefinition z.find packages items ⟨pkg, item⟩
  let scan : RuleScan := fun i n => collectRule z (n.toNat + 1) i n
  let hit := «open_$block_add_rule_2» («open_$block_add_rule_3» scan)
  open_add_rule («open_$block_add_rule_0» search «open_$block_add_rule_1» hit)
    g gi key.pkg key.item pp pi r

abbrev ruleMissCost : Nat := 3
abbrev ruleAfterLookup : Nat := 2
abbrev ruleHitCost : Nat := 2 + ruleAfterLookup

theorem omitted_rule (z : RuleStops) (g : Words) (gi : GraphIdx) (key : DefinitionId)
    (pp pi : Words) (r : Reqs)
    (missing : findDefinition z.find gi.rule_pkg gi.rule_item key = GATE_NONE) :
    runRule z g gi key pp pi r = (false, r) ∧
    Sufficient (fun f => «add_rule$fuel» f g gi key.pkg key.item pp pi r) (false, r) := by
  obtain ⟨cost, ready⟩ := (emitted_find z.find gi.rule_pkg gi.rule_item key).2
  constructor
  · simp only [runRule, open_add_rule, «open_$block_add_rule_0», «open_$block_add_rule_1»,
      Id.run, pure, missing]
    rfl
  · refine ⟨cost + ruleMissCost, ?_⟩
    intro f enough
    let spare := f - ruleMissCost
    have total : f = spare + ruleMissCost := by unfold spare; omega
    have found := ready (spare + 1) (by unfold spare; omega)
    rw [missing] at found
    rw [total]
    simp only [«add_rule$fuel», «$block_add_rule_0$fuel», «$block_add_rule_1$fuel»,
      found, Option.bind_eq_bind, Option.bind_some]
    rfl

def DirectWords (g : Words) (pos : UInt64) (auths : List UInt64) : Prop :=
  Segment g pos.toNat (auths.length.toUInt64 :: auths)

theorem emitted_rule (z : RuleStops) (g : Words) (gi : GraphIdx) (key : DefinitionId)
    (trail : List DefinitionId) (r : Reqs) (auths : List UInt64) (j : UInt64)
    (present : findDefinition z.find gi.rule_pkg gi.rule_item key = j)
    (valid : j ≠ GATE_NONE) (input : DirectWords g (at_c gi.rule_pos j) auths)
    (fits : trail.length < 2^64) (rows : r.auth.size + auths.length < 2^64) :
    let pp := (trail.map (·.pkg)).toArray
    let pi := (trail.map (·.item)).toArray
    runRule z g gi key pp pi r = (true, rememberAll r trail auths) ∧
    Sufficient (fun f => «add_rule$fuel» f g gi key.pkg key.item pp pi r)
      (true, rememberAll r trail auths) := by
  obtain ⟨start, ready⟩ := (emitted_find z.find gi.rule_pkg gi.rule_item key).2
  have read := segment_head input
  have size : auths.length.toUInt64.toNat = auths.length :=
    Nat.mod_eq_of_lt (show auths.length < 2^64 by omega)
  obtain ⟨scan, cost, fuel⟩ := collect_rule z g trail fits auths 0 auths.length.toUInt64
    (at_c gi.rule_pos j + 1) r (segment_tail input).1 (by simp [size]) rows
  constructor
  · simp only [runRule, open_add_rule, «open_$block_add_rule_0», «open_$block_add_rule_2»,
      «open_$block_add_rule_3», Id.run, pure, present, beq_iff_eq, read, size]
    split
    · rename_i same; exact (valid same).elim
    exact scan
  · refine ⟨start + cost + ruleHitCost, ?_⟩
    intro f enough
    let spare := f - ruleHitCost
    have total : f = spare + ruleHitCost := by unfold spare; omega
    have found := ready (spare + ruleAfterLookup) (by unfold spare ruleHitCost ruleAfterLookup at *; omega)
    rw [present] at found
    rw [total]
    simp only [«add_rule$fuel», «$block_add_rule_0$fuel», «$block_add_rule_2$fuel»,
      «$block_add_rule_3$fuel», found, Option.bind_eq_bind, Option.bind_some, beq_iff_eq, read]
    split
    · rename_i same; exact (valid same).elim
    exact fuel spare (by unfold spare; omega)

theorem rule_body {g : Words} {p : UInt64} {rules : List RuleRow}
    (h : Segment g p.toNat (rules.flatMap RuleRow.pack)) {row : RuleRow}
    {j : Nat} (which : rules[j]? = some row) :
    ∃ pos, (bodyOffsets RuleRow.pack p.toNat rules)[j]? = some pos ∧ DirectWords g pos row.direct := by
  induction rules generalizing p j with
  | nil => simp at which
  | cons first rest ih =>
    simp only [List.flatMap_cons] at h
    obtain ⟨front, tail⟩ := segment_split h
    obtain ⟨_, _, offset, next, _⟩ := direct_offsets front
    cases j with
    | zero =>
      simp at which
      subst row
      refine ⟨p + definitionWidth, by simp only [bodyOffsets, List.getElem?_cons_zero, offset], ?_⟩
      rw [show p + definitionWidth = p + 1 + 1 by rw [UInt64.add_assoc]; rfl]
      exact (segment_tail (segment_tail front).1).1
    | succ j =>
      rw [← next] at tail
      simp only [bodyOffsets, List.getElem?_cons_succ, ← next]
      exact ih tail (by simpa using which)

theorem packed_rule_body (nodes : List NodeRow) (rules : List RuleRow)
    (fits : (packGraph nodes rules).size < 2^64) {j : Nat} (small : j < 2^64)
    {row : RuleRow} (which : rules[j]? = some row) :
    DirectWords (packGraph nodes rules) (at_c (graphColumns nodes rules).rule_pos j.toUInt64)
      row.direct := by
  let g := packGraph nodes rules
  have allRows : Segment g graphStart.toNat (nodes.flatMap NodeRow.pack ++ rules.flatMap RuleRow.pack) :=
    ⟨fits, [nodes.length.toUInt64, rules.length.toUInt64], [], by simp [g, packGraph], rfl⟩
  have encoded := (segment_split allRows).2
  let base := graphStart.toNat + (nodes.flatMap NodeRow.pack).length
  have bound := segment_bound encoded
  have size : base.toUInt64.toNat = base := Nat.mod_eq_of_lt (show base < 2^64 by unfold base; omega)
  have atBase : Segment g base.toUInt64.toNat (rules.flatMap RuleRow.pack) := by rwa [size]
  obtain ⟨pos, read, result⟩ := rule_body atBase which
  rw [size] at read
  have addr : at_c (graphColumns nodes rules).rule_pos j.toUInt64 = pos := by
    apply word_present
    simp only [graphColumns, withRules, withNodes, emptyIndex, Array.empty_append,
      show j.toUInt64.toNat = j from Nat.mod_eq_of_lt small, List.getElem?_toArray]
    exact read
  rw [addr]
  exact result

theorem packed_handler (nodes : List NodeRow) (rules : List RuleRow)
    (fits : (packGraph nodes rules).size < 2^64) (room : rules.length ≤ GATE_NONE.toNat)
    (z : RuleStops) (key : DefinitionId) (trail : List DefinitionId) (r : Reqs)
    (short : trail.length < 2^64) (space : ∀ row ∈ rules, r.auth.size + row.direct.length < 2^64) :
    let g := packGraph nodes rules
    let gi := graphColumns nodes rules
    let pp := (trail.map (·.pkg)).toArray
    let pi := (trail.map (·.item)).toArray
    let result := runRule z g gi key pp pi r
    Sufficient (fun f => «add_rule$fuel» f g gi key.pkg key.item pp pi r) result ∧
    (result = (false, r) ↔ key ∉ rules.map (·.id)) ∧
    (∀ j, (h : j < rules.length) → rules[j].id = key →
      (∀ i, (lt : i < j) → rules[i].id ≠ key) →
      result = (true, rememberAll r trail rules[j].direct) ∧
      ∀ a, a ∈ result.2.auth.toList ↔ a ∈ r.auth.toList ∨ a ∈ rules[j].direct) := by
  intro g gi pp pi result
  let keys := rules.map (·.id)
  have count : keys.length = rules.length := List.length_map _
  have defn : DefinitionSearch z.find gi.rule_pkg gi.rule_item keys key := by
    have search := definition_search z.find keys key (by omega)
    simp only [gi, graphColumns, withRules, withNodes, emptyIndex, Array.empty_append]
    simpa only [keys, List.map_map, Function.comp_def] using search
  have fitsWord := UInt64.toNat_lt GATE_NONE
  have hit : ∀ j, (h : j < keys.length) → keys[j] = key →
      (∀ i, (lt : i < j) → keys[i] ≠ key) →
      let row := rules[j]'(by omega)
      result = (true, rememberAll r trail row.direct) ∧
      Sufficient (fun f => «add_rule$fuel» f g gi key.pkg key.item pp pi r) result := by
    intro j h matchId before row
    have size : j.toUInt64.toNat = j := Nat.mod_eq_of_lt (show j < 2^64 by omega)
    have pos : rules[j]? = some row := List.getElem?_eq_getElem (by omega)
    have valid : j.toUInt64 ≠ GATE_NONE := by
      rw [Ne, ← UInt64.toNat_inj, size]
      omega
    have encoded := packed_rule_body nodes rules fits (by omega) pos
    obtain ⟨run, ready⟩ := emitted_rule z g gi key trail r row.direct j.toUInt64
      ((defn.2.2 j h).mpr ⟨matchId, before⟩) valid encoded short (space row (List.mem_of_getElem? pos))
    have eq : result = (true, rememberAll r trail row.direct) := run
    exact ⟨eq, by rwa [eq]⟩
  have settled : Sufficient (fun f => «add_rule$fuel» f g gi key.pkg key.item pp pi r) result ∧
      (result = (false, r) ↔ key ∉ keys) := by
    cases matchId : keys.findIdx? (sameDefinition key) with
    | none =>
      have missing : key ∉ keys := by
        intro member
        have impossible := (List.findIdx?_eq_none_iff.mp matchId) _ member
        simp [sameDefinition] at impossible
      obtain ⟨eq, ready⟩ := omitted_rule z g gi key pp pi r (defn.2.1.mpr missing)
      have unchanged : result = (false, r) := eq
      exact ⟨by rwa [unchanged], fun _ => missing, fun _ => unchanged⟩
    | some j =>
      obtain ⟨h, same, earlier⟩ := List.findIdx?_eq_some_iff_getElem.mp matchId
      simp only [same_definition] at same earlier
      obtain ⟨eq, ready⟩ := hit j h same earlier
      have member : key ∈ keys := same ▸ List.getElem_mem h
      exact ⟨ready, by simp [eq, member]⟩
  refine ⟨settled.1, settled.2, ?_⟩
  intro j h same earlier
  obtain ⟨eq, _⟩ := hit j (by omega) (by simpa [keys]) (by
    intro i lt
    simpa [keys] using earlier i lt)
  exact ⟨eq, fun a => by rw [eq]; exact collected_member _ _ _ a⟩

structure AuthorityWitness where
  auth : UInt64
  trail : List DefinitionId

def startOffsets : Nat → List AuthorityWitness → List UInt64
  | _, [] => []
  | p, w :: rest => p.toUInt64 :: startOffsets (p + w.trail.length) rest

def storedColumns (entries : List AuthorityWitness) : Reqs :=
  let path := entries.flatMap (·.trail)
  ⟨(entries.map (·.auth)).toArray, (startOffsets 0 entries).toArray,
    (entries.map (fun w => w.trail.length.toUInt64)).toArray,
    (path.map (·.pkg)).toArray, (path.map (·.item)).toArray⟩

theorem offsets_append (p : Nat) (entries : List AuthorityWitness) (w : AuthorityWitness) :
    startOffsets p (entries ++ [w]) =
      startOffsets p entries ++ [(p + (entries.flatMap (·.trail)).length).toUInt64] := by
  induction entries generalizing p with
  | nil => simp [startOffsets]
  | cons first rest ih =>
    simp only [List.cons_append, startOffsets, ih, List.flatMap_cons, List.length_append, Nat.add_assoc]

theorem stored_append (entries : List AuthorityWitness) (w : AuthorityWitness) :
    addWitness (storedColumns entries) w.auth w.trail = storedColumns (entries ++ [w]) := by
  simp [storedColumns, addWitness, copyColumns, offsets_append, List.flatMap_append]

def keepFirst (entries : List AuthorityWitness) (auth : UInt64) (trail : List DefinitionId) :=
  if auth ∈ entries.map (·.auth) then entries else entries ++ [AuthorityWitness.mk auth trail]

theorem stored_first (entries : List AuthorityWitness) (auth : UInt64) (trail : List DefinitionId) :
    rememberWitness (storedColumns entries) auth trail = storedColumns (keepFirst entries auth trail) := by
  have keys : (storedColumns entries).auth.toList = entries.map (·.auth) := by simp [storedColumns]
  unfold rememberWitness keepFirst
  rw [keys]
  split
  · rfl
  · exact stored_append entries ⟨auth, trail⟩

def keepWitnesses (entries : List AuthorityWitness) (auths : List UInt64) (trail : List DefinitionId) :=
  auths.foldl (fun state auth => keepFirst state auth trail) entries

theorem first_witnesses (entries : List AuthorityWitness) (auths : List UInt64) (trail : List DefinitionId)
    (unique : (entries.map (·.auth)).Nodup) :
    let final := keepWitnesses entries auths trail
    rememberAll (storedColumns entries) trail auths = storedColumns final ∧
      (final.map (·.auth)).Nodup ∧ entries <+: final ∧
      ∀ a, a ∈ final.map (·.auth) ↔ a ∈ entries.map (·.auth) ∨ a ∈ auths := by
  have step : ∀ es a, ((es : List AuthorityWitness).map (·.auth)).Nodup →
      ((keepFirst es a trail).map (·.auth)).Nodup ∧ es <+: keepFirst es a trail := by
    intro es a nodup
    unfold keepFirst
    split
    · exact ⟨nodup, by simp⟩
    · rename_i fresh
      simp only [List.map_append, List.map_cons, List.map_nil]
      exact ⟨List.nodup_append.mpr ⟨nodup, by simp, by
        intro x hx y hy
        simp at hy
        exact fun eq => fresh ((eq.trans hy) ▸ hx)⟩, by simp⟩
  have collected : rememberAll (storedColumns entries) trail auths =
      storedColumns (keepWitnesses entries auths trail) ∧
      ((keepWitnesses entries auths trail).map (·.auth)).Nodup ∧ entries <+: keepWitnesses entries auths trail := by
    induction auths generalizing entries with
    | nil => exact ⟨rfl, unique, by simp [keepWitnesses]⟩
    | cons a rest ih =>
      obtain ⟨uniq, ext⟩ := step entries a unique
      obtain ⟨eq, keys, prior⟩ := ih (keepFirst entries a trail) uniq
      refine ⟨?_, keys, ext.trans prior⟩
      change rememberAll (rememberWitness (storedColumns entries) a trail) trail rest = _
      rwa [stored_first]
  refine ⟨collected.1, collected.2.1, collected.2.2, ?_⟩
  intro a
  have member := collected_member (storedColumns entries) trail auths a
  rw [collected.1] at member
  simpa [storedColumns] using member

theorem handler_witnesses (nodes : List NodeRow) (rules : List RuleRow)
    (fits : (packGraph nodes rules).size < 2^64) (room : rules.length ≤ GATE_NONE.toNat)
    (z : RuleStops) (key : DefinitionId) (trail : List DefinitionId) (entries : List AuthorityWitness)
    (short : trail.length < 2^64) (space : ∀ row ∈ rules, entries.length + row.direct.length < 2^64)
    (unique : (entries.map (·.auth)).Nodup) (j : Nat) (h : j < rules.length)
    (selected : rules[j].id = key) (first : ∀ i, (lt : i < j) → rules[i].id ≠ key) :
    let g := packGraph nodes rules
    let gi := graphColumns nodes rules
    let pp := (trail.map (·.pkg)).toArray
    let pi := (trail.map (·.item)).toArray
    let final := keepWitnesses entries rules[j].direct trail
    runRule z g gi key pp pi (storedColumns entries) = (true, storedColumns final) ∧
      Sufficient (fun f => «add_rule$fuel» f g gi key.pkg key.item pp pi (storedColumns entries))
        (true, storedColumns final) ∧
      (final.map (·.auth)).Nodup ∧ entries <+: final ∧
      ∀ a, a ∈ final.map (·.auth) ↔ a ∈ entries.map (·.auth) ∨ a ∈ rules[j].direct := by
  obtain ⟨ready, _, legal⟩ := packed_handler nodes rules fits room z key trail
    (storedColumns entries) short (by simpa [storedColumns])
  obtain ⟨eq, _⟩ := legal j h selected first
  obtain ⟨cols, result⟩ := first_witnesses entries rules[j].direct trail unique
  rw [cols] at eq
  rw [eq] at ready
  exact ⟨eq, ready, result⟩

open ForgeHost

def stepWords (trail : List DefinitionId) : List UInt64 :=
  trail.flatMap (fun d => [d.pkg, d.item])

def pathReport (trail : List DefinitionId) := trail.length.toUInt64 :: stepWords trail
def witnessReport (entry : AuthorityWitness) := entry.auth :: pathReport entry.trail
def successReport (entries : List AuthorityWitness) : Words :=
  (REQ_OK :: entries.length.toUInt64 :: entries.flatMap witnessReport).toArray

theorem step_count (trail : List DefinitionId) :
    (stepWords trail).length = trail.length * PATH_STEP_WORDS := by
  induction trail with
  | nil => simp [stepWords]
  | cons d rest ih =>
    rw [show stepWords (d :: rest) = d.pkg :: d.item :: stepWords rest from rfl]
    simp only [List.length_cons, ih, PATH_STEP_WORDS]
    omega

theorem step_append (out : Words) (d : DefinitionId) (rest : List DefinitionId) :
    out ++ (stepWords (d :: rest)).toArray =
      (out.push d.pkg).push d.item ++ (stepWords rest).toArray := by
  rw [show stepWords (d :: rest) = d.pkg :: d.item :: stepWords rest from rfl]
  apply Array.toList_inj.mp
  simp

abbrev PushResume := UInt64 → UInt64 → Words → Words → Words → Unit × Words

def pushSteps (stop : PushResume) : Nat → PushResume
  | 0 => stop
  | k + 1 =>
    let step := «open_$block_push_path_2» («open_$block_push_path_4» (pushSteps stop k))
    «open_$block_push_path_1» step «open_$block_push_path_3»

abbrev pushStride : Nat := 3
abbrev pushExit : Nat := 2

theorem push_loop (stop : PushResume) (pp pi : Words) (trail : List DefinitionId)
    (i n : UInt64) (out : Words)
    (left : Segment pp i.toNat (trail.map (·.pkg))) (right : Segment pi i.toNat (trail.map (·.item)))
    (room : i.toNat + trail.length = n.toNat) :
    pushSteps stop (trail.length + 1) i n out pi pp = ((), out ++ (stepWords trail).toArray) ∧
    Sufficient (fun f => «$block_push_path_1$fuel» f i n out pi pp)
      ((), out ++ (stepWords trail).toArray) := by
  induction trail generalizing i out with
  | nil =>
    have last : ¬ i < n := by simp [UInt64.lt_iff_toNat_lt, ← room]
    simp only [stepWords, List.flatMap_nil, Array.append_empty]
    constructor
    · rw [List.length_nil, pushSteps]
      simp only [«open_$block_push_path_1», «open_$block_push_path_3», Id.run, pure,
        last, decide_false, Bool.false_eq_true, ↓reduceIte]
    · refine ⟨pushExit, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel enough]
      simp only [«$block_push_path_1$fuel», «$block_push_path_3$fuel», last, decide_false,
        Bool.false_eq_true, ↓reduceIte]
      rfl
  | cons d rest ih =>
    simp only [List.length_cons] at room
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have pkg : at_c pp i = d.pkg := segment_head left
    have item : at_c pi i = d.item := segment_head right
    obtain ⟨next, cost, fuel⟩ := ih (i + 1) ((out.push d.pkg).push d.item)
      (segment_tail left).1 (segment_tail right).1 (by rw [index_next more]; omega)
    rw [step_append]
    constructor
    · rw [List.length_cons, pushSteps]
      simp only [«open_$block_push_path_1», «open_$block_push_path_2», «open_$block_push_path_4»,
        Id.run, pure, more, decide_true, ↓reduceIte, pkg, item]
      exact next
    · refine ⟨cost + pushStride, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel (show pushStride ≤ f by omega)]
      simp only [«$block_push_path_1$fuel», «$block_push_path_2$fuel», «$block_push_path_4$fuel»,
        more, decide_true, ↓reduceIte, pkg, item]
      exact fuel _ (by omega)

def pushPath (stop : PushResume) (out pp pi : Words) : Unit × Words :=
  open_push_path («open_$block_push_path_0» (pushSteps stop (pp.size + 1))) out pp pi

abbrev pushEntry : Nat := 2

theorem emitted_push (stop : PushResume) (out : Words) (trail : List DefinitionId)
    (fits : trail.length < 2^64) :
    let pp := (trail.map (·.pkg)).toArray
    let pi := (trail.map (·.item)).toArray
    pushPath stop out pp pi = ((), out ++ (pathReport trail).toArray) ∧
    Sufficient (fun f => «push_path$fuel» f out pp pi) ((), out ++ (pathReport trail).toArray) := by
  have size : trail.length.toUInt64.toNat = trail.length := Nat.mod_eq_of_lt fits
  obtain ⟨run, cost, fuel⟩ := push_loop stop (trail.map (·.pkg)).toArray
    (trail.map (·.item)).toArray trail 0 trail.length.toUInt64 (out.push trail.length.toUInt64)
    ⟨by simpa, [], [], by simp, rfl⟩ ⟨by simpa, [], [], by simp, rfl⟩ (by simp [size])
  have report : out ++ (pathReport trail).toArray = out.push trail.length.toUInt64 ++
      (stepWords trail).toArray := by
    simp only [pathReport, Array.push_eq_append, Array.append_assoc, ← List.toArray_cons]
  dsimp only
  rw [report]
  constructor
  · unfold pushPath
    simp only [List.size_toArray, List.length_map, open_push_path, «open_$block_push_path_0»,
      Id.run, pure]
    exact run
  · refine ⟨cost + pushEntry, ?_⟩
    intro f enough
    rw [← Nat.sub_add_cancel (show pushEntry ≤ f by omega)]
    simp only [«push_path$fuel», «$block_push_path_0$fuel», List.size_toArray, List.length_map]
    exact fuel _ (by omega)

abbrev RowResume := UInt64 → UInt64 → Words → Bfs → Words × Bfs
abbrev StepResume := UInt64 → UInt64 → UInt64 → UInt64 → Words → UInt64 → Bfs → Words × Bfs

structure ReportStops where
  rows : RowResume
  steps : StepResume

def reportSteps (stop : StepResume) (resume : RowResume) : Nat → StepResume
  | 0 => stop
  | k + 1 =>
    let next := «open_$block_requirements_in_47» (reportSteps stop resume k)
    let done := «open_$block_requirements_in_46» («open_$block_requirements_in_48» resume)
    «open_$block_requirements_in_44» («open_$block_requirements_in_45» next) done

def reportRows (z : ReportStops) : Nat → RowResume
  | 0 => z.rows
  | k + 1 =>
    let inner : StepResume := fun i n j m =>
      reportSteps z.steps (reportRows z k) (m.toNat + 1) i n j m
    «open_$block_requirements_in_41» («open_$block_requirements_in_42» inner) «open_$block_requirements_in_43»

abbrev stepStride : Nat := 3
abbrev stepExit : Nat := 3

theorem report_steps (stop : StepResume) (resume : RowResume) (trail : List DefinitionId)
    (i n j m base : UInt64) (b : Bfs) (out g : Words)
    (left : Segment b.r.path_pkg (base.toNat + j.toNat) (trail.map (·.pkg)))
    (right : Segment b.r.path_item (base.toNat + j.toNat) (trail.map (·.item)))
    (room : j.toNat + trail.length = m.toNat) :
    let final := out ++ (stepWords trail).toArray
    let result := resume (i + 1) n final b
    reportSteps stop resume (trail.length + 1) i n j m out base b = result ∧
    (Sufficient (fun f => «$block_requirements_in_41$fuel» f (i + 1) n final b g) result →
      Sufficient (fun f => «$block_requirements_in_44$fuel» f i n j m out base b g) result) := by
  induction trail generalizing j out with
  | nil =>
    have last : ¬ j < m := by simp [UInt64.lt_iff_toNat_lt, ← room]
    simp only [stepWords, List.flatMap_nil, Array.append_empty]
    constructor
    · rw [List.length_nil, reportSteps]
      simp only [«open_$block_requirements_in_44», «open_$block_requirements_in_46»,
        «open_$block_requirements_in_48», Id.run, pure, last, decide_false, Bool.false_eq_true, ↓reduceIte]
    · rintro ⟨cost, fuel⟩
      refine ⟨cost + stepExit, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel (show stepExit ≤ f by omega)]
      simp only [«$block_requirements_in_44$fuel», «$block_requirements_in_46$fuel»,
        «$block_requirements_in_48$fuel», last, decide_false, Bool.false_eq_true, ↓reduceIte]
      exact fuel _ (by omega)
  | cons d rest ih =>
    simp only [List.length_cons] at room
    have more : j < m := by rw [UInt64.lt_iff_toNat_lt]; omega
    have bound := segment_bound left
    have pos : (base + j).toNat = base.toNat + j.toNat := by
      rw [UInt64.toNat_add, Nat.mod_eq_of_lt (by omega)]
    rw [← pos] at left right
    have pkg : at_c b.r.path_pkg (base + j) = d.pkg := segment_head left
    have item : at_c b.r.path_item (base + j) = d.item := segment_head right
    have address : (base + j + 1).toNat = base.toNat + (j + 1).toNat := by
      rw [(segment_tail left).2, pos, index_next more, Nat.add_assoc]
    obtain ⟨next, fuel⟩ := ih (j + 1) ((out.push d.pkg).push d.item)
      (address ▸ (segment_tail left).1) (address ▸ (segment_tail right).1)
      (by rw [index_next more]; omega)
    simp only [step_append]
    constructor
    · rw [List.length_cons, reportSteps]
      simp only [«open_$block_requirements_in_44», «open_$block_requirements_in_45»,
        «open_$block_requirements_in_47», Id.run, pure, more, decide_true, ↓reduceIte, pkg, item]
      exact next
    · intro ready
      obtain ⟨cost, run⟩ := fuel ready
      refine ⟨cost + stepStride, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel (show stepStride ≤ f by omega)]
      simp only [«$block_requirements_in_44$fuel», «$block_requirements_in_45$fuel»,
        «$block_requirements_in_47$fuel», more, decide_true, ↓reduceIte, pkg, item]
      exact run _ (by omega)

structure ReportColumns (r : Reqs) (i base : Nat) (entries : List AuthorityWitness) : Prop where
  auth : Segment r.auth i (entries.map (·.auth))
  starts : Segment r.pa i (startOffsets base entries)
  lengths : Segment r.pn i (entries.map (fun w => w.trail.length.toUInt64))
  packages : Segment r.path_pkg base ((entries.flatMap (·.trail)).map (·.pkg))
  items : Segment r.path_item base ((entries.flatMap (·.trail)).map (·.item))

theorem stored_report (entries : List AuthorityWitness) (rows : entries.length < 2^64)
    (steps : (entries.flatMap (·.trail)).length < 2^64) :
    ReportColumns (storedColumns entries) 0 0 entries := by
  have count : ∀ n, (startOffsets n entries).length = entries.length := by
    clear rows steps
    induction entries with
    | nil => simp [startOffsets]
    | cons entry rest ih => intro n; simp [startOffsets, ih]
  constructor <;> exact ⟨by simp only [storedColumns, count, List.size_toArray, List.length_map]; assumption,
    [], [], by simp [storedColumns], rfl⟩

theorem report_tail {r : Reqs} {i base : Nat} {w : AuthorityWitness} {rest : List AuthorityWitness}
    (h : ReportColumns r i base (w :: rest)) :
    ReportColumns r (i + 1) (base + w.trail.length) rest := by
  have a := h.auth
  have s := h.starts
  have n := h.lengths
  have p := h.packages
  have t := h.items
  simp only [List.map_cons, startOffsets] at a s n
  simp only [List.flatMap_cons, List.map_append] at p t
  exact ⟨(segment_split (xs := [w.auth]) (ys := rest.map (·.auth)) a).2,
    (segment_split (xs := [base.toUInt64]) (ys := startOffsets (base + w.trail.length) rest) s).2,
    (segment_split (xs := [w.trail.length.toUInt64]) (ys := rest.map (fun v => v.trail.length.toUInt64)) n).2,
    by simpa using (segment_split p).2, by simpa using (segment_split t).2⟩

abbrev reportStride : Nat := 2
abbrev reportExit : Nat := 2

theorem report_rows (z : ReportStops) (g : Words) (b : Bfs) (entries : List AuthorityWitness)
    (i n : UInt64) (base : Nat) (out : Words)
    (input : ReportColumns b.r i.toNat base entries)
    (room : i.toNat + entries.length = n.toNat) :
    let result := (out ++ (entries.flatMap witnessReport).toArray, b)
    reportRows z (entries.length + 1) i n out b = result ∧
    Sufficient (fun f => «$block_requirements_in_41$fuel» f i n out b g) result := by
  induction entries generalizing i base out with
  | nil =>
    have last : ¬ i < n := by simp [UInt64.lt_iff_toNat_lt, ← room]
    simp only [List.flatMap_nil, Array.append_empty]
    constructor
    · rw [List.length_nil, reportRows]
      simp only [«open_$block_requirements_in_41», «open_$block_requirements_in_43»,
        Id.run, pure, last, decide_false, Bool.false_eq_true, ↓reduceIte]
    · refine ⟨reportExit, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel enough]
      simp only [«$block_requirements_in_41$fuel», «$block_requirements_in_43$fuel»,
        last, decide_false, Bool.false_eq_true, ↓reduceIte]
      rfl
  | cons w rest ih =>
    simp only [List.length_cons] at room
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have auth : at_c b.r.auth i = w.auth := segment_head input.auth
    have start : at_c b.r.pa i = base.toUInt64 := segment_head input.starts
    have size : at_c b.r.pn i = w.trail.length.toUInt64 := segment_head input.lengths
    have p := input.packages
    have t := input.items
    simp only [List.flatMap_cons, List.map_append] at p t
    have bound := segment_bound (segment_split p).1
    rw [List.length_map] at bound
    have addr : base.toUInt64.toNat = base := Nat.mod_eq_of_lt (show base < 2^64 by omega)
    have len : w.trail.length.toUInt64.toNat = w.trail.length :=
      Nat.mod_eq_of_lt (show w.trail.length < 2^64 by omega)
    let header := (out.push w.auth).push w.trail.length.toUInt64
    let written := header ++ (stepWords w.trail).toArray
    obtain ⟨next, ready⟩ := ih (i + 1) (base + w.trail.length) written
      (by rw [index_next more]; exact report_tail input) (by rw [index_next more]; omega)
    obtain ⟨loop, enough⟩ := report_steps z.steps (reportRows z (rest.length + 1)) w.trail i n 0
      w.trail.length.toUInt64 base.toUInt64 b header g
      (by simpa [addr] using (segment_split p).1) (by simpa [addr] using (segment_split t).1)
      (by simp [len])
    rw [next] at loop enough
    obtain ⟨cost, fuel⟩ := enough ready
    have words : out ++ ((w :: rest).flatMap witnessReport).toArray =
        written ++ (rest.flatMap witnessReport).toArray := by
      apply Array.toList_inj.mp
      simp [written, header, witnessReport, pathReport]
    simp only [words]
    constructor
    · rw [List.length_cons, reportRows]
      simp only [«open_$block_requirements_in_41», «open_$block_requirements_in_42»,
        Id.run, pure, more, decide_true, ↓reduceIte, auth, start, size, len]
      exact loop
    · refine ⟨cost + reportStride, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel (show reportStride ≤ f by omega)]
      simp only [«$block_requirements_in_41$fuel», «$block_requirements_in_42$fuel»,
        more, decide_true, ↓reduceIte, auth, start, size]
      exact fuel _ (by omega)

def sendSuccess (z : ReportStops) (out : Words) (b : Bfs) : Words × Bfs :=
  let rows := reportRows z (b.r.auth.size + 1)
  «open_$block_requirements_in_14» («open_$block_requirements_in_13» rows) out b

abbrev successEntry : Nat := 2

theorem emitted_success (z : ReportStops) (g : Words) (b : Bfs) (entries : List AuthorityWitness)
    (stored : b.r = storedColumns entries) (rows : entries.length < 2^64)
    (steps : (entries.flatMap (·.trail)).length < 2^64) :
    sendSuccess z #[] b = (successReport entries, b) ∧
    Sufficient (fun f => «$block_requirements_in_14$fuel» f #[] b g) (successReport entries, b) := by
  have count : b.r.auth.size = entries.length := by simp [stored, storedColumns]
  obtain ⟨run, cost, fuel⟩ := report_rows z g b entries 0 entries.length.toUInt64 0
    #[REQ_OK, entries.length.toUInt64] (by rw [stored]; exact stored_report entries rows steps)
    (by rw [UInt64.toNat_zero, Nat.zero_add]; exact (Nat.mod_eq_of_lt rows).symm)
  have report : #[REQ_OK, entries.length.toUInt64] ++ (entries.flatMap witnessReport).toArray =
      successReport entries := by
    apply Array.toList_inj.mp
    simp [successReport]
  rw [report] at run fuel
  constructor
  · simp only [sendSuccess, «open_$block_requirements_in_14», «open_$block_requirements_in_13»,
      Id.run, pure, count]
    exact run
  · refine ⟨cost + successEntry, ?_⟩
    intro f enough
    rw [← Nat.sub_add_cancel (show successEntry ≤ f by omega)]
    simp only [«$block_requirements_in_14$fuel», «$block_requirements_in_13$fuel», count]
    exact fuel _ (by omega)

theorem segment_read {data : Words} {p : Nat} {xs : List UInt64} (h : Segment data p xs)
    {j : Nat} {w : UInt64} (read : xs[j]? = some w) : data[p + j]? = some w := by
  obtain ⟨pre, post, eq, len⟩ := h.read
  have bound := (List.getElem?_eq_some_iff.mp read).choose
  rw [← Array.getElem?_toList, eq, List.append_assoc, List.getElem?_append_right (by omega),
    show p + j - pre.length = j by omega, List.getElem?_append_left bound]
  exact read

theorem packed_witness {reqs : Words} {p : Nat} {w : AuthorityWitness}
    (h : Segment reqs p (witnessReport w)) :
    WitnessRecord reqs p.toUInt64 w.auth w.trail.length.toUInt64 (stepWords w.trail) := by
  have bound := segment_bound h
  have read := h.read
  obtain ⟨pre, post, eq, len⟩ := read
  have size := congrArg List.length eq
  simp only [Array.length_toList, List.length_append, witnessReport, pathReport, List.length_cons,
    step_count, PATH_STEP_WORDS] at size bound
  have pos : p.toUInt64.toNat = p := Nat.mod_eq_of_lt (show p < 2^64 by omega)
  have steps : w.trail.length.toUInt64.toNat = w.trail.length :=
    Nat.mod_eq_of_lt (show w.trail.length < 2^64 by omega)
  refine ⟨h.fits, ?_, ?_, ?_, ?_, ?_⟩
  · rw [pos, step_count]
    unfold recordHeader PATH_STEP_WORDS
    omega
  · rw [pos, ← Nat.add_zero p]
    exact segment_read h (j := 0) rfl
  · rw [pos]
    exact segment_read h (j := 1) rfl
  · rw [steps, step_count]
  · intro j word atStep
    rw [pos, Nat.add_assoc]
    apply segment_read h
    rw [Nat.add_comm]
    exact atStep

theorem packed_result {reqs : Words} {p : Nat} {entries : List AuthorityWitness}
    (h : Segment reqs p (entries.flatMap witnessReport)) :
    PackedRecords reqs p (entries.map (·.auth)) ∧
    ∀ w ∈ entries, ∃ i, WitnessRecord reqs i w.auth w.trail.length.toUInt64 (stepWords w.trail) := by
  induction entries generalizing p with
  | nil => exact ⟨.done p, by simp⟩
  | cons w rest ih =>
    simp only [List.flatMap_cons] at h
    obtain ⟨front, tail⟩ := segment_split h
    have record := packed_witness front
    have size := segment_bound front
    have pos : p.toUInt64.toNat = p := Nat.mod_eq_of_lt (show p < 2^64 by omega)
    have length := record.length
    have bound := record.bound
    rw [pos, length] at bound
    have advance : p + (witnessReport w).length =
        p + recordHeader + w.trail.length.toUInt64.toNat * witnessWidth := by
      simp only [witnessReport, pathReport, List.length_cons, length, PATH_STEP_WORDS, witnessWidth,
        recordHeader]
      omega
    rw [advance] at tail
    obtain ⟨encoded, all⟩ := ih tail
    constructor
    · exact .more (by rw [← pos]; exact record.authority) (by rw [← pos]; exact record.count) bound encoded
    · intro e member
      rcases List.mem_cons.mp member with eq | previous
      · subst e; exact ⟨_, record⟩
      · exact all e previous

theorem report_size (entries : List AuthorityWitness) :
    entries.length + (entries.flatMap (·.trail)).length ≤ (entries.flatMap witnessReport).length := by
  induction entries with
  | nil => simp
  | cons w rest ih =>
    simp only [List.length_cons, List.flatMap_cons, List.length_append, witnessReport, pathReport,
      step_count, PATH_STEP_WORDS]
    omega

theorem success_records (z : ReportStops) (g : Words) (b : Bfs) (entries : List AuthorityWitness)
    (stored : b.r = storedColumns entries) (fits : (successReport entries).size < 2^64) :
    let result := sendSuccess z #[] b
    Sufficient (fun f => «$block_requirements_in_14$fuel» f #[] b g) result ∧
      result = (successReport entries, b) ∧
      sq result.1 REQ_CODE.toUInt64 = REQ_OK ∧
      (sq result.1 countField).toNat = (entries.map (·.auth)).length ∧
      PackedRecords result.1 firstRecord.toNat (entries.map (·.auth)) ∧
      ∀ w ∈ entries, ∃ i, WitnessRecord result.1 i w.auth w.trail.length.toUInt64 (stepWords w.trail) := by
  have encoded : Segment (successReport entries) firstRecord.toNat (entries.flatMap witnessReport) :=
    ⟨fits, [REQ_OK, entries.length.toUInt64], [], by simp [successReport], rfl⟩
  have bound := segment_bound encoded
  have size := report_size entries
  have rows : entries.length < 2^64 := by omega
  obtain ⟨result, ready⟩ := emitted_success z g b entries stored rows (by omega)
  dsimp only
  rw [result]
  refine ⟨ready, rfl, ?_, ?_, packed_result encoded⟩
  · apply word_present
    simp [successReport, REQ_CODE]
  · have count : sq (successReport entries) countField = entries.length.toUInt64 := by
      apply word_present
      simp [successReport, countField]
    rw [count, List.length_map]
    exact Nat.mod_eq_of_lt rows

theorem initial_faults (b : Bfs) (g : Words) (key : DefinitionId) :
    «open_$block_requirements_in_1» #[] b = (#[REQ_UNKNOWN_CALLEE], b) ∧
    Sufficient (fun f => «$block_requirements_in_1$fuel» f #[] b g) (#[REQ_UNKNOWN_CALLEE], b) ∧
    «open_$block_requirements_in_8» #[] b key.pkg key.item =
      (#[REQ_MISSING_HANDLER_RULE, key.pkg, key.item, 0], b) ∧
    Sufficient (fun f => «$block_requirements_in_8$fuel» f #[] b g key.pkg key.item)
      (#[REQ_MISSING_HANDLER_RULE, key.pkg, key.item, 0], b) := by
  refine ⟨rfl, ⟨1, ?_⟩, rfl, ⟨1, ?_⟩⟩ <;> intro f h <;> rw [← Nat.sub_add_cancel h] <;> rfl

def faultHeader (tag : UInt64) (d : DefinitionId) : Words := #[tag, d.pkg, d.item]

def faultWords (header : Words) (trail : List DefinitionId) := header ++ (pathReport trail).toArray

theorem missing_node (stop : PushResume) (b : Bfs) (g : Words) (d : DefinitionId)
    (trail : List DefinitionId) (fits : trail.length < 2^64)
    (pkg : b.pp = (trail.map (·.pkg)).toArray) (item : b.pi = (trail.map (·.item)).toArray) :
    let result := (faultWords (faultHeader REQ_MISSING_NODE d) trail, b)
    «open_$block_requirements_in_18» (pushPath stop) #[] d.pkg d.item b = result ∧
    Sufficient (fun f => «$block_requirements_in_18$fuel» f #[] d.pkg d.item b g) result := by
  obtain ⟨push, cost, fuel⟩ := emitted_push stop (faultHeader REQ_MISSING_NODE d) trail fits
  rw [← pkg, ← item] at push fuel
  constructor
  · simp only [«open_$block_requirements_in_18», Id.run, pure]
    erw [push]
    rfl
  · refine ⟨cost + 1, ?_⟩
    intro f enough
    have done := fuel (f - 1) (by omega)
    dsimp only at done
    rw [← Nat.sub_add_cancel (show 1 ≤ f by omega)]
    simp only [«$block_requirements_in_18$fuel», Option.bind_eq_bind]
    erw [done]
    rfl

theorem missing_handler (stop : PushResume) (b : Bfs) (g : Words) (d : DefinitionId)
    (trail : List DefinitionId) (fits : trail.length < 2^64)
    (pkg : b.pp = (trail.map (·.pkg)).toArray) (item : b.pi = (trail.map (·.item)).toArray) :
    let result := (faultWords (faultHeader REQ_MISSING_HANDLER_RULE d) trail, b)
    «open_$block_requirements_in_35» (pushPath stop) #[] d.pkg d.item b = result ∧
    Sufficient (fun f => «$block_requirements_in_35$fuel» f #[] d.pkg d.item b g) result := by
  obtain ⟨push, cost, fuel⟩ := emitted_push stop (faultHeader REQ_MISSING_HANDLER_RULE d) trail fits
  rw [← pkg, ← item] at push fuel
  constructor
  · simp only [«open_$block_requirements_in_35», Id.run, pure]
    erw [push]
    rfl
  · refine ⟨cost + 1, ?_⟩
    intro f enough
    have done := fuel (f - 1) (by omega)
    dsimp only at done
    rw [← Nat.sub_add_cancel (show 1 ≤ f by omega)]
    simp only [«$block_requirements_in_35$fuel», Option.bind_eq_bind]
    erw [done]
    rfl

-- Req::Unresolved in authority.ves. The host uses its final match arm.
def unresolvedTag : UInt64 := 4

theorem unresolved_edge (stop : PushResume) (b : Bfs) (g : Words) (pos : UInt64) (d : DefinitionId)
    (trail : List DefinitionId) (fits : trail.length < 2^64)
    (pkg : b.pp = (trail.map (·.pkg)).toArray) (item : b.pi = (trail.map (·.item)).toArray) :
    let header := (faultHeader unresolvedTag d).push (at_s g (pos + 1))
    let result := (faultWords header trail, b)
    «open_$block_requirements_in_33» (pushPath stop) pos #[] d.pkg d.item b g = result ∧
    Sufficient (fun f => «$block_requirements_in_33$fuel» f pos #[] d.pkg d.item b g) result := by
  intro header
  obtain ⟨push, cost, fuel⟩ := emitted_push stop header trail fits
  rw [← pkg, ← item] at push fuel
  constructor
  · simp only [«open_$block_requirements_in_33», Id.run, pure]
    erw [push]
    rfl
  · refine ⟨cost + 1, ?_⟩
    intro f enough
    have done := fuel (f - 1) (by omega)
    dsimp only at done
    rw [← Nat.sub_add_cancel (show 1 ≤ f by omega)]
    simp only [«$block_requirements_in_33$fuel», Option.bind_eq_bind]
    erw [done]
    rfl

theorem reported_permission {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow}
    (tab : ExpansionTable x rows) (z : GateStops) (stop : ReportStops)
    (g : Words) (b : Bfs) (entries : List AuthorityWitness)
    (stored : b.r = storedColumns entries) (fits : (successReport entries).size < 2^64)
    (op row : UInt64) (s : Scratch) (out : Words) (origins : List UInt64)
    (room : origins.length = (wd x (row + originCount)).toNat)
    (read : ∀ k id, origins[k]? = some id → x[row.toNat + firstOrigin.toNat + k]? = some id)
    (valid : ∀ id ∈ origins, ∀ w ∈ entries, Recorded t x rows id w.auth) :
    let result := sendSuccess stop #[] b
    let checked := afterCheck z x result.1 op row s out
    let run := checkRecords z result.1 (wd x (row + originCount)) op out row s x
    Sufficient (fun f => «$block_requirements_in_14$fuel» f #[] b g) result ∧
      sq result.1 REQ_CODE.toUInt64 = REQ_OK ∧
      (∀ a, a ∈ checked.1.sorted.toList ↔ a ∈ entries.map (·.auth)) ∧
      (run.2.2 = auditOnly out op checked.1.sorted ↔
        ∀ id ∈ origins, ∀ w ∈ entries, t.permits id w.auth) := by
  obtain ⟨ready, result, code, count, records, _⟩ := success_records stop g b entries stored fits
  let input : GateInput t x rows row (sendSuccess stop #[] b).1 :=
    ⟨origins, entries.map (·.auth), room, read, count, records, by rw [result]; exact fits, by simpa⟩
  obtain ⟨keys, _, permission⟩ := operation_permission tab z _ op row s out input
  refine ⟨ready, code, keys, ?_⟩
  simpa [input] using permission

theorem reported_rejection (stop : ReportStops) (g : Words) (b : Bfs) (entries : List AuthorityWitness)
    (stored : b.r = storedColumns entries) (fits : (successReport entries).size < 2^64)
    (w : AuthorityWitness) (member : w ∈ entries) (op origin : UInt64)
    (x c d o : Words) (exhausted : PolicyResume) (positive : 0 < c.size)
    (capacity : denialWords * (c.size + 1) < 2^64) :
    let result := sendSuccess stop #[] b
    Sufficient (fun f => «$block_requirements_in_14$fuel» f #[] b g) result ∧
      ∃ pos, let run := runRequirement exhausted x result.1 pos op origin c d o
             let pairs := denialPairs x w.auth (sq c 0) c.toList
             «check_requirement$fuel» checkReserve x result.1 pos op origin c d o = some run ∧
               run.2.2.toList = o.toList ++ hostRejection op origin w.auth w.trail.length.toUInt64
                 (stepWords w.trail) pairs := by
  obtain ⟨ready, _, _, _, _, reports⟩ := success_records stop g b entries stored fits
  obtain ⟨pos, record⟩ := reports w member
  exact ⟨ready, pos, emitted_rejection record op origin x c d o exhausted positive capacity⟩

open ForgeHost

abbrev QueueResume := Words → UInt64 → Bfs → Words → GraphIdx → Words × Bfs
abbrev NodeScan := UInt64 → UInt64 → UInt64 → Words → UInt64 → UInt64 →
  UInt64 → UInt64 → Bfs → Words → GraphIdx → Words × Bfs

structure WalkStops where
  rules : RuleStops
  paths : PathStops
  reports : ReportStops
  push : PushResume
  edges : NodeScan
  direct : NodeScan
  queue : QueueResume

def visitChild (z : WalkStops) (b : Bfs) (pkg item parent : UInt64) :=
  runEnqueue z.rules.find b ⟨pkg, item⟩ parent

def visitRule (z : WalkStops) (g : Words) (gi : GraphIdx) (pkg item : UInt64) :=
  runRule z.rules g gi ⟨pkg, item⟩

def scanEdges (z : WalkStops) (resume : QueueResume) : Nat → NodeScan
  | 0 => z.edges
  | k + 1 =>
    let next := «open_$block_requirements_in_40» (scanEdges z resume k)
    let put := «open_$block_requirements_in_31» (visitChild z) next
    let join := «open_$block_requirements_in_34» put
    let found := «open_$block_requirements_in_36» («open_$block_requirements_in_37» join)
    let missing := «open_$block_requirements_in_35» (pushPath z.push)
    let rule := «open_$block_requirements_in_32» (visitRule z) missing found
    let unknown := «open_$block_requirements_in_33» (pushPath z.push)
    let other := «open_$block_requirements_in_30» rule unknown
    let check := «open_$block_requirements_in_27» («open_$block_requirements_in_29» put) other
    «open_$block_requirements_in_26» check («open_$block_requirements_in_28» resume)

def scanDirect (z : WalkStops) (resume : QueueResume) : Nat → NodeScan
  | 0 => z.direct
  | k + 1 =>
    let next := «open_$block_requirements_in_25» (scanDirect z resume k)
    let add := «open_$block_requirements_in_23» (runAdd z.rules.witnesses) next
    let edges : NodeScan := fun i n => scanEdges z resume (n.toNat + 1) i n
    «open_$block_requirements_in_22» add («open_$block_requirements_in_24» edges)

def readVisit (z : WalkStops) (packages items parents : Words) (i : UInt64) (pp pi : Words) :=
  open_build_path («open_$block_build_path_0» (runPath z.paths (packages.size + 1)))
    packages items parents i pp pi

def findVisit (z : WalkStops) (packages items : Words) (pkg item : UInt64) :=
  findDefinition z.rules.find packages items ⟨pkg, item⟩

def nodeHit (z : WalkStops) (resume : QueueResume) :=
  let direct : NodeScan := fun i n => scanDirect z resume (n.toNat + 1) i n
  «open_$block_requirements_in_19» («open_$block_requirements_in_20» direct)

def scanQueue (z : WalkStops) : Nat → QueueResume
  | 0 => z.queue
  | k + 1 =>
    let missing := «open_$block_requirements_in_18» (pushPath z.push)
    let step := «open_$block_requirements_in_16» (readVisit z) (findVisit z) missing
      (nodeHit z (scanQueue z k))
    «open_$block_requirements_in_12» (sendSuccess z.reports) («open_$block_requirements_in_15» step)

def lookupGraph (z : WalkStops) (rounds : Nat) : GraphLookup :=
  let start := «open_$block_requirements_in_7» (scanQueue z rounds)
  let seed := «open_$block_requirements_in_10» (visitChild z) start
  let fault := «open_$block_requirements_in_8»
  let rule := «open_$block_requirements_in_6» (visitRule z) fault («open_$block_requirements_in_9» seed)
  let call := «open_$block_requirements_in_5» (visitChild z) start
  let pick := «open_$block_requirements_in_3» call rule
  let clear := «open_$block_requirements_in_2» pick
  open_requirements_in («open_$block_requirements_in_0» «open_$block_requirements_in_1» clear)

def graphRequirements (z : WalkStops) (idx : IndexStops) (rounds : Nat) :=
  open_requirements («open_$block_requirements_0» (indexed idx) (lookupGraph z rounds))

abbrev directStride : Nat := 3
abbrev directExit : Nat := 2

theorem direct_loop (z : WalkStops) (resume : QueueResume) (g : Words) (gi : GraphIdx)
    (i n pos head parent : UInt64) (src : DefinitionId) (b : Bfs)
    (trail : List DefinitionId) (auths : List UInt64)
    (left : b.pp = (trail.map (·.pkg)).toArray) (right : b.pi = (trail.map (·.item)).toArray)
    (packed : Segment g pos.toNat auths) (room : i.toNat + auths.length = n.toNat)
    (fits : trail.length < 2^64) (space : b.r.auth.size + auths.length < 2^64) :
    let next := pos + auths.length.toUInt64
    let count := at_s g next
    let resultB := { b with r := rememberAll b.r trail auths }
    let result := scanEdges z resume (count.toNat + 1) 0 count (next + 1) #[]
      head parent src.pkg src.item resultB g gi
    scanDirect z resume (auths.length + 1) i n pos #[] head parent src.pkg src.item b g gi = result ∧
    (Sufficient (fun f => «$block_requirements_in_26$fuel» f 0 count (next + 1) #[]
       head parent src.pkg src.item resultB g gi) result →
     Sufficient (fun f => «$block_requirements_in_22$fuel» f i n pos #[]
       head parent src.pkg src.item b g gi) result) := by
  induction auths generalizing i pos b with
  | nil =>
    have last : ¬ i < n := by simp [UInt64.lt_iff_toNat_lt, ← room]
    simp only [List.length_nil, show (0 : Nat).toUInt64 = 0 from rfl, UInt64.add_zero, rememberAll, List.foldl_nil]
    constructor
    · rw [scanDirect]
      simp only [«open_$block_requirements_in_22», «open_$block_requirements_in_24»,
        Id.run, pure, last, decide_false, Bool.false_eq_true, ↓reduceIte]
    · rintro ⟨cost, fuel⟩
      refine ⟨cost + directExit, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel (show directExit ≤ f by omega)]
      simp only [«$block_requirements_in_22$fuel», «$block_requirements_in_24$fuel», last,
        decide_false, Bool.false_eq_true, ↓reduceIte]
      exact fuel _ (by omega)
  | cons auth rest ih =>
    simp only [List.length_cons] at room space
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have read := segment_head packed
    have bound := (witness_size b.r auth trail).1
    obtain ⟨add, start, visit⟩ := emitted_add z.rules.witnesses b.r auth trail fits (by omega)
    rw [← left, ← right] at add visit
    let updated := { b with r := rememberWitness b.r auth trail }
    have space' : updated.r.auth.size + rest.length < 2^64 := by unfold updated; dsimp; omega
    obtain ⟨next, ready⟩ := ih (i + 1) (pos + 1) updated left right
      (segment_tail packed).1 (by rw [index_next more]; omega) space'
    have endPos : pos + (auth :: rest).length.toUInt64 = pos + 1 + rest.length.toUInt64 := by
      rw [List.length_cons, Nat.add_comm, Nat.toUInt64_eq, UInt64.ofNat_add, UInt64.add_assoc]
      rfl
    simp only [endPos]
    constructor
    · rw [List.length_cons, scanDirect]
      simp only [«open_$block_requirements_in_22», «open_$block_requirements_in_23»,
        «open_$block_requirements_in_25», Id.run, pure, more, decide_true, ↓reduceIte, read, add]
      exact next
    · intro finished
      obtain ⟨cost, fuel⟩ := ready finished
      refine ⟨start + cost + directStride, ?_⟩
      intro f enough
      let spare := f - directStride
      have total : f = spare + directStride := by unfold spare; omega
      have found := visit (spare + 1) (by unfold spare; omega)
      rw [total]
      simp only [«$block_requirements_in_22$fuel», «$block_requirements_in_23$fuel»,
        «$block_requirements_in_25$fuel», more, decide_true, ↓reduceIte, read, found,
        Option.bind_eq_bind, Option.bind_some]
      exact fuel spare (by unfold spare; omega)

def EdgeRun (z : WalkStops) (resume : QueueResume) (g : Words) (gi : GraphIdx)
    (r : Nat) (i n pos head parent : UInt64) (src : DefinitionId) (b : Bfs) (result : Words × Bfs) : Prop :=
  scanEdges z resume (r + 1) i n pos #[] head parent src.pkg src.item b g gi = result ∧
  Sufficient (fun f => «$block_requirements_in_26$fuel» f i n pos #[] head parent src.pkg src.item b g gi)
    result

theorem read_offset {g : Words} {pos : UInt64} {xs : List UInt64} (h : Segment g pos.toNat xs)
    (i : UInt64) {v : UInt64} (present : xs[i.toNat]? = some v) : at_s g (pos + i) = v := by
  have size := segment_bound h
  have lt := (List.getElem?_eq_some_iff.mp present).choose
  apply word_present
  rw [UInt64.toNat_add, Nat.mod_eq_of_lt (by omega)]
  exact segment_read h present

abbrev endEdgeCost : Nat := 2

theorem edge_done (z : WalkStops) (resume : QueueResume) (g : Words) (gi : GraphIdx)
    (i n pos head parent : UInt64) (src : DefinitionId) (b : Bfs) (result : Words × Bfs)
    (last : ¬ i < n)
    (run : resume #[] head b g gi = result)
    (ready : Sufficient (fun f => «$block_requirements_in_12$fuel» f #[] head b g gi) result) :
    EdgeRun z resume g gi 0 i n pos head parent src b result := by
  constructor
  · rw [scanEdges]
    simp only [«open_$block_requirements_in_26», «open_$block_requirements_in_28», Id.run, pure,
      last, decide_false, Bool.false_eq_true, ↓reduceIte]
    exact run
  · obtain ⟨cost, fuel⟩ := ready
    refine ⟨cost + endEdgeCost, ?_⟩
    intro f enough
    rw [← Nat.sub_add_cancel (show endEdgeCost ≤ f by omega)]
    simp only [«$block_requirements_in_26$fuel», «$block_requirements_in_28$fuel», last,
      decide_false, Bool.false_eq_true, ↓reduceIte]
    exact fuel _ (by omega)

abbrev enqueueEdgeCost : Nat := 2

def enqueueEdge (z : WalkStops) (resume : QueueResume) (r : Nat) :=
  «open_$block_requirements_in_31» (visitChild z)
    («open_$block_requirements_in_40» (scanEdges z resume (r + 1)))

theorem enqueue_edge (z : WalkStops) (resume : QueueResume) (g : Words) (gi : GraphIdx)
    (r : Nat) (i n pos head parent : UInt64) (src target : DefinitionId)
    (b : Bfs) (result : Words × Bfs)
    (tail : EdgeRun z resume g gi r (i + 1) n pos head parent src
      (runEnqueue z.rules.find b target parent).2 result) :
    enqueueEdge z resume r i n pos #[] target.pkg target.item head parent src.pkg src.item b g gi = result ∧
    Sufficient (fun f => «$block_requirements_in_31$fuel» f i n pos #[] target.pkg target.item
      head parent src.pkg src.item b g gi) result := by
  obtain ⟨run, cost, fuel⟩ := tail
  obtain ⟨start, visit⟩ := (emitted_enqueue z.rules.find b target parent).2
  have frame : let next := (runEnqueue z.rules.find b target parent).2
               {b with par_pkg := next.par_pkg, par_item := next.par_item, par_parent := next.par_parent, q := next.q} = next := by
    rw [(emitted_enqueue z.rules.find b target parent).1]
    split <;> rfl
  constructor
  · simp only [enqueueEdge, «open_$block_requirements_in_31», «open_$block_requirements_in_40»,
      Id.run, pure]
    erw [frame]
    exact run
  · refine ⟨start + cost + enqueueEdgeCost, ?_⟩
    intro f enough
    let spare := f - enqueueEdgeCost
    have total : f = spare + enqueueEdgeCost := by unfold spare; omega
    have ready := visit (spare + 1) (by unfold spare; omega)
    rw [total]
    simp only [«$block_requirements_in_31$fuel», «$block_requirements_in_40$fuel», ready,
      Option.bind_eq_bind, Option.bind_some]
    rw [frame]
    exact fuel spare (by unfold spare; omega)

abbrev callEdgeCost : Nat := 3
def edgePkg : UInt64 := 1
def edgeItem : UInt64 := 2
def handlerPkg : UInt64 := 3
def handlerItem : UInt64 := 4

theorem call_edge (z : WalkStops) (resume : QueueResume) (g : Words) (gi : GraphIdx)
    (r : Nat) (i n pos head parent : UInt64) (src target : DefinitionId)
    (b : Bfs) (result : Words × Bfs) (more : i < n)
    (input : Segment g pos.toNat (GraphEdge.call target).pack)
    (tail : EdgeRun z resume g gi r (i + 1) n (pos + callWidth) head parent src
      (runEnqueue z.rules.find b target parent).2 result) :
    EdgeRun z resume g gi (r + 1) i n pos head parent src b result := by
  have tag := segment_head input
  have pkg := read_offset input edgePkg (v := target.pkg) rfl
  have item := read_offset input edgeItem (v := target.item) rfl
  obtain ⟨run, cost, ready⟩ := enqueue_edge z resume g gi r i n (pos + callWidth) head parent
    src target b result tail
  unfold edgePkg at pkg
  unfold edgeItem at item
  constructor
  · rw [scanEdges]
    simp only [«open_$block_requirements_in_26», «open_$block_requirements_in_27»,
      «open_$block_requirements_in_29», Id.run, pure, more, decide_true, ↓reduceIte, tag,
      EDGE_CALL, beq_self_eq_true, pkg, item]
    exact run
  · refine ⟨cost + callEdgeCost, ?_⟩
    intro f enough
    rw [← Nat.sub_add_cancel (show callEdgeCost ≤ f by omega)]
    simp only [«$block_requirements_in_26$fuel», «$block_requirements_in_27$fuel»,
      «$block_requirements_in_29$fuel», more, decide_true, ↓reduceIte, tag, EDGE_CALL, beq_self_eq_true,
      pkg, item]
    exact ready _ (by omega)

abbrev dispatchOtherCost : Nat := 3

theorem unknown_edge (z : WalkStops) (resume : QueueResume) (g : Words) (gi : GraphIdx)
    (r : Nat) (i n pos head parent : UInt64) (src : DefinitionId)
    (b : Bfs) (note : UInt64) (more : i < n)
    (input : Segment g pos.toNat (GraphEdge.unresolved note).pack)
    (trail : List DefinitionId) (fits : trail.length < 2^64)
    (pkg : b.pp = (trail.map (·.pkg)).toArray) (item : b.pi = (trail.map (·.item)).toArray) :
    EdgeRun z resume g gi (r + 1) i n pos head parent src b
      (faultWords ((faultHeader unresolvedTag src).push note) trail, b) := by
  have tag := segment_head input
  have read := read_offset input 1 (v := note) rfl
  obtain ⟨run, cost, ready⟩ := unresolved_edge z.push b g pos src trail fits pkg item
  rw [read] at run ready
  constructor
  · rw [scanEdges]
    simp only [«open_$block_requirements_in_26», «open_$block_requirements_in_27»,
      «open_$block_requirements_in_30», Id.run, pure, more, decide_true, ↓reduceIte, tag,
      EDGE_UNRESOLVED, beq_iff_eq]
    exact run
  · refine ⟨cost + dispatchOtherCost, ?_⟩
    intro f enough
    rw [← Nat.sub_add_cancel (show dispatchOtherCost ≤ f by omega)]
    simp only [«$block_requirements_in_26$fuel», «$block_requirements_in_27$fuel»,
      «$block_requirements_in_30$fuel», more, decide_true, ↓reduceIte, tag, EDGE_UNRESOLVED,
      beq_iff_eq]
    exact ready _ (by omega)

def onHandler (z : WalkStops) (resume : QueueResume) (r : Nat) :=
  let join := «open_$block_requirements_in_34» (enqueueEdge z resume r)
  let found := «open_$block_requirements_in_36» («open_$block_requirements_in_37» join)
  let missing := «open_$block_requirements_in_35» (pushPath z.push)
  «open_$block_requirements_in_32» (visitRule z) missing found

theorem handler_edge (z : WalkStops) (resume : QueueResume) (g : Words) (gi : GraphIdx)
    (r : Nat) (i n pos head parent : UInt64) (src eff target : DefinitionId)
    (b : Bfs) (result : Words × Bfs) (more : i < n)
    (input : Segment g pos.toNat (GraphEdge.handler eff target).pack)
    (run : onHandler z resume r i n pos #[] head parent src.pkg src.item b g gi = result)
    (fuel : Sufficient (fun f => «$block_requirements_in_32$fuel» f i n pos #[]
      head parent src.pkg src.item b g gi) result) :
    EdgeRun z resume g gi (r + 1) i n pos head parent src b result := by
  have tag := segment_head input
  constructor
  · rw [scanEdges]
    simp only [«open_$block_requirements_in_26», «open_$block_requirements_in_27»,
      «open_$block_requirements_in_30», Id.run, pure, more, decide_true, ↓reduceIte, tag,
      EDGE_HANDLER, beq_iff_eq]
    exact run
  · obtain ⟨cost, ready⟩ := fuel
    refine ⟨cost + dispatchOtherCost, ?_⟩
    intro f enough
    rw [← Nat.sub_add_cancel (show dispatchOtherCost ≤ f by omega)]
    simp only [«$block_requirements_in_26$fuel», «$block_requirements_in_27$fuel»,
      «$block_requirements_in_30$fuel», more, decide_true, ↓reduceIte, tag, EDGE_HANDLER,
      beq_iff_eq]
    exact ready _ (by omega)

def RuleRun (z : WalkStops) (g : Words) (gi : GraphIdx) (eff : DefinitionId)
    (b : Bfs) (ok : Bool) (r : Reqs) : Prop :=
  runRule z.rules g gi eff b.pp b.pi b.r = (ok, r) ∧
    Sufficient (fun f => «add_rule$fuel» f g gi eff.pkg eff.item b.pp b.pi b.r) (ok, r)

theorem handler_fault (z : WalkStops) (resume : QueueResume) (g : Words) (gi : GraphIdx)
    (r : Nat) (i n pos head parent : UInt64) (src eff target : DefinitionId)
    (b : Bfs) (more : i < n)
    (input : Segment g pos.toNat (GraphEdge.handler eff target).pack)
    (trail : List DefinitionId) (fits : trail.length < 2^64)
    (pkg : b.pp = (trail.map (·.pkg)).toArray) (item : b.pi = (trail.map (·.item)).toArray)
    (rule : RuleRun z g gi eff b false b.r) :
    EdgeRun z resume g gi (r + 1) i n pos head parent src b
      (faultWords (faultHeader REQ_MISSING_HANDLER_RULE eff) trail, b) := by
  have ep := read_offset input edgePkg (v := eff.pkg) rfl
  have ei := read_offset input edgeItem (v := eff.item) rfl
  unfold edgePkg at ep
  unfold edgeItem at ei
  obtain ⟨check, start, call⟩ := rule
  obtain ⟨miss, cost, fault⟩ := missing_handler z.push b g eff trail fits pkg item
  apply handler_edge z resume g gi r i n pos head parent src eff target b _ more input
  · simp only [onHandler, «open_$block_requirements_in_32», Id.run, pure, ep, ei, visitRule, check,
      Bool.not_false, ↓reduceIte]
    exact miss
  · refine ⟨start + cost + 1, ?_⟩
    intro f enough
    have ready := call (f - 1) (by omega)
    rw [← Nat.sub_add_cancel (show 1 ≤ f by omega)]
    simp only [«$block_requirements_in_32$fuel», ep, ei, ready, Option.bind_eq_bind, Option.bind_some,
      Bool.not_false, ↓reduceIte]
    exact fault (f - 1) (by omega)

abbrev handlerJoin : Nat := 3
abbrev handlerCost : Nat := handlerJoin + 1

theorem handler_found (z : WalkStops) (resume : QueueResume) (g : Words) (gi : GraphIdx)
    (r : Nat) (i n pos head parent : UInt64) (src eff target : DefinitionId)
    (b : Bfs) (records : Reqs) (result : Words × Bfs) (more : i < n)
    (input : Segment g pos.toNat (GraphEdge.handler eff target).pack)
    (rule : RuleRun z g gi eff b true records)
    (tail : EdgeRun z resume g gi r (i + 1) n (pos + handlerWidth) head parent src
      (runEnqueue z.rules.find { b with r := records } target parent).2 result) :
    EdgeRun z resume g gi (r + 1) i n pos head parent src b result := by
  have ep := read_offset input edgePkg (v := eff.pkg) rfl
  have ei := read_offset input edgeItem (v := eff.item) rfl
  have tp := read_offset input handlerPkg (v := target.pkg) rfl
  have ti := read_offset input handlerItem (v := target.item) rfl
  unfold edgePkg at ep
  unfold edgeItem at ei
  unfold handlerPkg at tp
  unfold handlerItem at ti
  obtain ⟨check, start, call⟩ := rule
  obtain ⟨run, cost, ready⟩ := enqueue_edge z resume g gi r i n (pos + handlerWidth)
    head parent src target { b with r := records } result tail
  apply handler_edge z resume g gi r i n pos head parent src eff target b _ more input
  · simp only [onHandler, «open_$block_requirements_in_32», «open_$block_requirements_in_36»,
      «open_$block_requirements_in_37», «open_$block_requirements_in_34», Id.run, pure,
      ep, ei, tp, ti, visitRule, check, Bool.not_true, Bool.false_eq_true, ↓reduceIte]
    exact run
  · refine ⟨start + cost + handlerCost, ?_⟩
    intro f enough
    let spare := f - handlerCost
    have total : f = spare + handlerCost := by unfold spare; omega
    have called := call (spare + handlerJoin) (by unfold spare; omega)
    rw [total]
    simp only [«$block_requirements_in_32$fuel», «$block_requirements_in_36$fuel»,
      «$block_requirements_in_37$fuel», «$block_requirements_in_34$fuel», ep, ei, tp, ti,
      called, Option.bind_eq_bind, Option.bind_some, Bool.not_true, Bool.false_eq_true, ↓reduceIte]
    exact ready spare (by unfold spare; omega)

def QueueRun (z : WalkStops) (rounds : Nat) (g : Words) (gi : GraphIdx)
    (head : UInt64) (b : Bfs) (result : Words × Bfs) : Prop :=
  scanQueue z rounds #[] head b g gi = result ∧
    Sufficient (fun f => «$block_requirements_in_12$fuel» f #[] head b g gi) result

theorem queue_exit (z : WalkStops) (rounds : Nat) (g : Words) (gi : GraphIdx)
    (head : UInt64) (b : Bfs) (entries : List AuthorityWitness)
    (last : head ≥ b.q.size.toUInt64) (stored : b.r = storedColumns entries)
    (fits : (successReport entries).size < 2^64) :
    QueueRun z (rounds + 1) g gi head b (successReport entries, b) := by
  obtain ⟨ready, run, _⟩ := success_records z.reports g b entries stored fits
  rw [run] at ready
  constructor
  · rw [scanQueue]
    simp only [«open_$block_requirements_in_12», Id.run, pure, last, decide_true, ↓reduceIte]
    exact run
  · obtain ⟨cost, fuel⟩ := ready
    refine ⟨cost + 1, ?_⟩
    intro f enough
    rw [← Nat.sub_add_cancel (show 1 ≤ f by omega)]
    simp only [«$block_requirements_in_12$fuel», last, decide_true, ↓reduceIte]
    exact fuel _ (by omega)

def NodeRun (z : WalkStops) (resume : QueueResume) (g : Words) (gi : GraphIdx)
    (head parent j : UInt64) (src : DefinitionId) (b : Bfs) (result : Words × Bfs) : Prop :=
  nodeHit z resume j #[] head parent src.pkg src.item b g gi = result ∧
    Sufficient (fun f => «$block_requirements_in_19$fuel» f j #[] head parent src.pkg src.item b g gi) result

abbrev nodeReadCost : Nat := 2

theorem node_direct (z : WalkStops) (resume : QueueResume) (g : Words) (gi : GraphIdx)
    (head parent j : UInt64) (src : DefinitionId) (b : Bfs) (result : Words × Bfs)
    (trail : List DefinitionId) (auths : List UInt64)
    (left : b.pp = (trail.map (·.pkg)).toArray) (right : b.pi = (trail.map (·.item)).toArray)
    (fits : trail.length < 2^64) (space : b.r.auth.size + auths.length < 2^64)
    (input : DirectWords g (at_c gi.node_pos j) auths) :
    let pos := at_c gi.node_pos j + 1 + auths.length.toUInt64
    EdgeRun z resume g gi (at_s g pos).toNat 0 (at_s g pos) (pos + 1) head parent src
      { b with r := rememberAll b.r trail auths } result →
    NodeRun z resume g gi head parent j src b result := by
  intro pos edges
  have size : auths.length.toUInt64.toNat = auths.length :=
    Nat.mod_eq_of_lt (show auths.length < 2^64 by omega)
  have read := segment_head input
  obtain ⟨run, ready⟩ := direct_loop z resume g gi 0 auths.length.toUInt64
    (at_c gi.node_pos j + 1) head parent src b trail auths left right
    (segment_tail input).1 (by simp [size]) fits space
  rw [edges.1] at run ready
  constructor
  · simp only [nodeHit, «open_$block_requirements_in_19», «open_$block_requirements_in_20»,
      Id.run, pure, read, size]
    exact run
  · obtain ⟨cost, fuel⟩ := ready edges.2
    refine ⟨cost + nodeReadCost, ?_⟩
    intro f enough
    rw [← Nat.sub_add_cancel (show nodeReadCost ≤ f by omega)]
    simp only [«$block_requirements_in_19$fuel», «$block_requirements_in_20$fuel», read]
    exact fuel _ (by omega)

def withTrail (b : Bfs) (trail : List DefinitionId) : Bfs :=
  { b with pp := (trail.map (·.pkg)).toArray, pi := (trail.map (·.item)).toArray }

def PathReady (z : WalkStops) (b : Bfs) (i : UInt64) (trail : List DefinitionId) : Prop :=
  readVisit z b.par_pkg b.par_item b.par_parent i b.pp b.pi = pathColumns trail ∧
  Sufficient (fun f => «build_path$fuel» f b.par_pkg b.par_item b.par_parent i b.pp b.pi)
    (pathColumns trail)

abbrev visitCost : Nat := 3

theorem queue_visit (z : WalkStops) (rounds : Nat) (g : Words) (gi : GraphIdx)
    (head : UInt64) (b : Bfs) (result : Words × Bfs) (src : DefinitionId) (trail : List DefinitionId)
    (live : head < b.q.size.toUInt64) (qi : at_c b.q head = head)
    (pkg : at_c b.par_pkg head = src.pkg) (item : at_c b.par_item head = src.item)
    (path : PathReady z b head trail) (j : UInt64)
    (lookup : findDefinition z.rules.find gi.node_pkg gi.node_item src = j)
    (miss : j = GATE_NONE →
      «open_$block_requirements_in_18» (pushPath z.push) #[] src.pkg src.item (withTrail b trail) = result ∧
      Sufficient (fun f => «$block_requirements_in_18$fuel» f #[] src.pkg src.item (withTrail b trail) g) result)
    (hit : j ≠ GATE_NONE → NodeRun z (scanQueue z rounds) g gi (head + 1) head j src
      (withTrail b trail) result) :
    QueueRun z (rounds + 1) g gi head b result := by
  have more : ¬ head ≥ b.q.size.toUInt64 := by
    rw [UInt64.lt_iff_toNat_lt] at live
    rw [GE.ge, UInt64.le_iff_toNat_le]
    omega
  obtain ⟨run, pathCost, copy⟩ := path
  obtain ⟨findCost, search⟩ := (emitted_find z.rules.find gi.node_pkg gi.node_item src).2
  rw [lookup] at search
  have found : findVisit z gi.node_pkg gi.node_item src.pkg src.item = j := lookup
  constructor
  · rw [scanQueue]
    simp only [«open_$block_requirements_in_12», «open_$block_requirements_in_15»,
      «open_$block_requirements_in_16», Id.run, pure, more, decide_false, Bool.false_eq_true, ↓reduceIte,
      qi, pkg, item, run, found, beq_iff_eq]
    split
    · rename_i h; exact (miss h).1
    · rename_i h; exact (hit h).1
  · by_cases absent : j = GATE_NONE
    · obtain ⟨cost, fuel⟩ := (miss absent).2
      refine ⟨pathCost + findCost + cost + visitCost, ?_⟩
      intro f enough
      let spare := f - visitCost
      have total : f = spare + visitCost := by unfold spare; omega
      have copied := copy spare (by unfold spare; omega)
      have selected := search spare (by unfold spare; omega)
      rw [total]
      simp only [«$block_requirements_in_12$fuel», «$block_requirements_in_15$fuel»,
        «$block_requirements_in_16$fuel», more, decide_false, Bool.false_eq_true, ↓reduceIte, qi,
        pkg, item, copied, selected, Option.bind_eq_bind, Option.bind_some, beq_iff_eq]
      split
      · exact fuel spare (by unfold spare; omega)
      · rename_i different; exact (different absent).elim
    · obtain ⟨cost, fuel⟩ := (hit absent).2
      refine ⟨pathCost + findCost + cost + visitCost, ?_⟩
      intro f enough
      let spare := f - visitCost
      have total : f = spare + visitCost := by unfold spare; omega
      have copied := copy spare (by unfold spare; omega)
      have selected := search spare (by unfold spare; omega)
      rw [total]
      simp only [«$block_requirements_in_12$fuel», «$block_requirements_in_15$fuel»,
        «$block_requirements_in_16$fuel», more, decide_false, Bool.false_eq_true, ↓reduceIte, qi,
        pkg, item, copied, selected, Option.bind_eq_bind, Option.bind_some, beq_iff_eq]
      split
      · rename_i same; exact (absent same).elim
      · exact fuel spare (by unfold spare; omega)

def LookupRun (z : WalkStops) (rounds : Nat) (g : Words) (gi : GraphIdx) (b : Bfs)
    (kind a i c d : UInt64) (result : Words × Bfs) : Prop :=
  lookupGraph z rounds g gi b kind a i c d = result ∧
  Sufficient (fun f => «requirements_in$fuel» f g gi b kind a i c d) result

def queueRoot (z : WalkStops) (b : Bfs) (src : DefinitionId) : Bfs :=
  (runEnqueue z.rules.find b src GATE_NONE).2

abbrev indirectEntry : Nat := 2

theorem lookup_indirect (z : WalkStops) (rounds : Nat) (g : Words) (gi : GraphIdx)
    (b : Bfs) (a i c d : UInt64) :
    LookupRun z rounds g gi b AUTH_OP_INDIRECT a i c d (#[REQ_UNKNOWN_CALLEE], b) := by
  obtain ⟨run, ⟨cost, ready⟩, _⟩ := initial_faults b g ⟨a, i⟩
  constructor
  · simp only [lookupGraph, open_requirements_in, «open_$block_requirements_in_0», Id.run, pure,
      AUTH_OP_INDIRECT, beq_self_eq_true, ↓reduceIte]
    exact run
  · refine ⟨cost + indirectEntry, ?_⟩
    intro f enough
    rw [← Nat.sub_add_cancel (show indirectEntry ≤ f by omega)]
    simp only [«requirements_in$fuel», «$block_requirements_in_0$fuel», AUTH_OP_INDIRECT,
      beq_self_eq_true, ↓reduceIte]
    exact ready _ (by omega)

abbrev useEntry : Nat := 6

theorem lookup_use (z : WalkStops) (rounds : Nat) (g : Words) (gi : GraphIdx)
    (b : Bfs) (src : DefinitionId) (c d : UInt64) (result : Words × Bfs)
    (next : QueueRun z rounds g gi 0 (queueRoot z (bfs_clear b).2 src) result) :
    LookupRun z rounds g gi b AUTH_OP_USE src.pkg src.item c d result := by
  obtain ⟨run, cost, fuel⟩ := next
  obtain ⟨start, ready⟩ := (emitted_enqueue z.rules.find (bfs_clear b).2 src GATE_NONE).2
  constructor
  · simp only [lookupGraph, open_requirements_in, «open_$block_requirements_in_0»,
      «open_$block_requirements_in_2», «open_$block_requirements_in_3», «open_$block_requirements_in_5»,
      «open_$block_requirements_in_7», Id.run, pure, AUTH_OP_USE, beq_iff_eq,
      ↓reduceIte]
    exact run
  · refine ⟨start + cost + useEntry, ?_⟩
    intro f enough
    let spare := f - useEntry
    have total : f = spare + useEntry := by unfold spare; omega
    have put := ready (spare + 1) (by unfold spare; omega)
    dsimp only at put
    rw [total]
    simp only [«requirements_in$fuel», «$block_requirements_in_0$fuel», «$block_requirements_in_2$fuel»,
      «$block_requirements_in_3$fuel», «$block_requirements_in_5$fuel», «$block_requirements_in_7$fuel»,
      AUTH_OP_USE, beq_iff_eq, ↓reduceIte]
    erw [put]
    simp only [Option.bind_eq_bind, Option.bind_some]
    exact fuel spare (by unfold spare; omega)

abbrev rootRuleEntry : Nat := 5

theorem lookup_missing (z : WalkStops) (rounds : Nat) (g : Words) (gi : GraphIdx) (b : Bfs)
    (eff src : DefinitionId) (rule : RuleRun z g gi eff (bfs_clear b).2 false (bfs_clear b).2.r) :
    LookupRun z rounds g gi b AUTH_OP_HANDLER eff.pkg eff.item src.pkg src.item
      (#[REQ_MISSING_HANDLER_RULE, eff.pkg, eff.item, 0], (bfs_clear b).2) := by
  obtain ⟨run, start, ready⟩ := rule
  obtain ⟨_, _, missing, cost, fuel⟩ := initial_faults (bfs_clear b).2 g eff
  constructor
  · simp only [lookupGraph, open_requirements_in, «open_$block_requirements_in_0»,
      «open_$block_requirements_in_2», «open_$block_requirements_in_3», «open_$block_requirements_in_6»,
      Id.run, pure, AUTH_OP_HANDLER, beq_iff_eq, ↓reduceIte, visitRule, run, Bool.not_false]
    exact missing
  · refine ⟨start + cost + rootRuleEntry, ?_⟩
    intro f enough
    let spare := f - rootRuleEntry
    have total : f = spare + rootRuleEntry := by unfold spare; omega
    have call := ready spare (by unfold spare; omega)
    rw [total]
    simp only [«requirements_in$fuel», «$block_requirements_in_0$fuel», «$block_requirements_in_2$fuel»,
      «$block_requirements_in_3$fuel», «$block_requirements_in_6$fuel», AUTH_OP_HANDLER, beq_iff_eq,
      ↓reduceIte, call,
      Option.bind_eq_bind, Option.bind_some, Bool.not_false]
    exact fuel spare (by unfold spare; omega)

abbrev rootAfterRule : Nat := 3
abbrev handlerEntry : Nat := rootRuleEntry + rootAfterRule

theorem lookup_handler (z : WalkStops) (rounds : Nat) (g : Words) (gi : GraphIdx) (b : Bfs)
    (eff src : DefinitionId) (r : Reqs) (result : Words × Bfs)
    (rule : RuleRun z g gi eff (bfs_clear b).2 true r)
    (next : QueueRun z rounds g gi 0 (queueRoot z { (bfs_clear b).2 with r := r } src) result) :
    LookupRun z rounds g gi b AUTH_OP_HANDLER eff.pkg eff.item src.pkg src.item result := by
  obtain ⟨check, start, ready⟩ := rule
  obtain ⟨run, cost, fuel⟩ := next
  obtain ⟨init, seed⟩ := (emitted_enqueue z.rules.find { (bfs_clear b).2 with r := r } src GATE_NONE).2
  constructor
  · simp only [lookupGraph, open_requirements_in, «open_$block_requirements_in_0»,
      «open_$block_requirements_in_2», «open_$block_requirements_in_3», «open_$block_requirements_in_6»,
      «open_$block_requirements_in_9», «open_$block_requirements_in_10», «open_$block_requirements_in_7»,
      Id.run, pure, AUTH_OP_HANDLER, beq_iff_eq, ↓reduceIte, visitRule, check, Bool.not_true, Bool.false_eq_true]
    exact run
  · refine ⟨start + init + cost + handlerEntry, ?_⟩
    intro f enough
    let spare := f - handlerEntry
    have total : f = spare + handlerEntry := by unfold spare; omega
    have call := ready (spare + rootAfterRule) (by unfold spare; omega)
    have put := seed (spare + 1) (by unfold spare; omega)
    dsimp only at put
    rw [total]
    simp only [«requirements_in$fuel», «$block_requirements_in_0$fuel», «$block_requirements_in_2$fuel»,
      «$block_requirements_in_3$fuel», «$block_requirements_in_6$fuel», «$block_requirements_in_9$fuel»,
      «$block_requirements_in_10$fuel», «$block_requirements_in_7$fuel», AUTH_OP_HANDLER, beq_iff_eq,
      ↓reduceIte, call,
      Option.bind_eq_bind, Option.bind_some, Bool.not_true, Bool.false_eq_true]
    erw [put]
    simp only [Option.bind_some]
    exact fuel spare (by unfold spare; omega)

theorem emitted_requirements (z : WalkStops) (idx : IndexStops) (rounds : Nat) (g : Words)
    (kind a i c d : UInt64) (result : Words × Bfs)
    (run : LookupRun z rounds g (indexed idx g) bfs_new kind a i c d result) :
    graphRequirements z idx rounds g kind a i c d = result.1 ∧
    Sufficient (fun f => «requirements$fuel» f g kind a i c d) result.1 := by
  obtain ⟨eq, cost, ready⟩ := run
  obtain ⟨start, init⟩ := (emitted_index idx g).2
  constructor
  · simp only [graphRequirements, open_requirements, «open_$block_requirements_0», Id.run, pure, eq]
  · refine ⟨start + cost + 1, ?_⟩
    intro f enough
    have built := init (f - 1) (by omega)
    have lookup := ready (f - 1) (by omega)
    rw [← Nat.sub_add_cancel (show 1 ≤ f by omega)]
    simp only [«requirements$fuel», built, lookup, Option.bind_eq_bind, Option.bind_some]
    rfl

open ForgeHost

-- Each graph table is searched by the first matching definition.
-- Keep the selected row itself, so graph edges and requirements use
-- exactly the same shadowing rule as the extracted search.
def Selected {α : Type} (rows : List α) (id : α → DefinitionId) (key : DefinitionId) (row : α) : Prop :=
  ∃ j, ∃ h : j < rows.length, rows[j] = row ∧ id row = key ∧ ∀ i, (lt : i < j) → id rows[i] ≠ key

theorem select_row {α : Type} (rows : List α) (id : α → DefinitionId) (key : DefinitionId) :
    key ∉ rows.map id ∨ ∃ row, Selected rows id key row := by
  cases found : (rows.map id).findIdx? (sameDefinition key) with
  | none =>
    left
    intro member
    have absent := (List.findIdx?_eq_none_iff.mp found) _ member
    simp [sameDefinition] at absent
  | some j =>
    obtain ⟨bound, hit, first⟩ := List.findIdx?_eq_some_iff_getElem.mp found
    simp only [same_definition, List.getElem_map] at hit first
    rw [List.length_map] at bound
    exact Or.inr ⟨rows[j], j, bound, rfl, hit, first⟩

theorem selected_unique {α : Type} {rows : List α} {id : α → DefinitionId} {key : DefinitionId}
    {a b : α} (x : Selected rows id key a) (y : Selected rows id key b) : a = b := by
  obtain ⟨i, hi, rfl, akey, left⟩ := x
  obtain ⟨j, hj, rfl, bkey, right⟩ := y
  have same : i = j := by
    by_cases lt : i < j
    · exact (right i lt akey).elim
    by_cases gt : j < i
    · exact (left j gt bkey).elim
    omega
  subst j
  rfl

theorem selected_member {α : Type} {rows : List α} {id : α → DefinitionId} {key : DefinitionId}
    {a : α} (x : Selected rows id key a) : a ∈ rows ∧ key ∈ rows.map id := by
  obtain ⟨j, bound, rfl, rfl, _⟩ := x
  exact ⟨List.getElem_mem bound, List.mem_map_of_mem (List.getElem_mem bound)⟩

abbrev PickNode (nodes : List NodeRow) := Selected nodes (fun n => n.id)
abbrev PickRule (rules : List RuleRow) := Selected rules RuleRow.id

def follows (nodes : List NodeRow) : GraphStep :=
  fun src dst => ∃ node, PickNode nodes src node ∧ dst ∈ node.edges.filterMap graphTarget

def edgeNeeds (rules : List RuleRow) (edges : List GraphEdge) (a : UInt64) : Prop :=
  ∃ eff target rule, GraphEdge.handler eff target ∈ edges ∧ PickRule rules eff rule ∧ a ∈ rule.direct

def nodeNeeds (nodes : List NodeRow) (rules : List RuleRow) (src : DefinitionId) (a : UInt64) : Prop :=
  ∃ node, PickNode nodes src node ∧ (a ∈ node.direct ∨ edgeNeeds rules node.edges a)

def edgeValid (rules : List RuleRow) : GraphEdge → Prop
  | .call _ => True
  | .handler eff _ => ∃ row, PickRule rules eff row
  | .unresolved _ => False

def nodeValid (nodes : List NodeRow) (rules : List RuleRow) (src : DefinitionId) : Prop :=
  ∃ node, PickNode nodes src node ∧ ∀ e ∈ node.edges, edgeValid rules e

def subjectKeys (records : List AuthorityWitness) := records.map (·.auth)

structure GraphLayout where
  nodes : List NodeRow
  rules : List RuleRow
  fits : (packGraph nodes rules).size < 2^64
  nodeRoom : nodes.length ≤ GATE_NONE.toNat
  ruleRoom : rules.length ≤ GATE_NONE.toNat
  auths : List UInt64
  direct : ∀ n ∈ nodes, n.direct ⊆ auths
  handler : ∀ r ∈ rules, r.direct ⊆ auths
  directRoom : ∀ n ∈ nodes, auths.length + n.direct.length < 2^64
  handlerRoom : ∀ r ∈ rules, auths.length + r.direct.length < 2^64

def GraphLayout.words (l : GraphLayout) := packGraph l.nodes l.rules
def GraphLayout.index (l : GraphLayout) := graphColumns l.nodes l.rules

structure SearchSpace (l : GraphLayout) (root : DefinitionId) extends GraphDomain (follows l.nodes) root where
  -- Capacity for all authority records and their longest simple witnesses.
  output : REQ_RECORDS + l.auths.length * (recordHeader + keys.length * PATH_STEP_WORDS) < 2^64

structure Stored (l : GraphLayout) (root : DefinitionId) (domain : SearchSpace l root)
    (r : Reqs) (entries : List AuthorityWitness) : Prop where
  columns : r = storedColumns entries
  unique : (subjectKeys entries).Nodup
  known : subjectKeys entries ⊆ l.auths
  paths : ∀ w ∈ entries, w.trail.length ≤ domain.keys.length

variable {layout : GraphLayout} {root : DefinitionId} {domain : SearchSpace layout root}
  {r : Reqs} {entries : List AuthorityWitness}

theorem stored_size (h : Stored layout root domain r entries) : entries.length ≤ layout.auths.length := by
  simpa [subjectKeys] using h.unique.length_le_of_subset h.known

theorem stored_room (h : Stored layout root domain r entries) :
    (successReport entries).size < 2^64 := by
  have upper : (entries.flatMap witnessReport).length ≤
      entries.length * (recordHeader + domain.keys.length * PATH_STEP_WORDS) := by
    have paths := h.paths
    clear h
    induction entries with
    | nil => simp
    | cons w rest ih =>
      have tail := ih (fun v hv => paths v (by simp [hv]))
      have step := paths w (by simp)
      simp only [List.flatMap_cons, List.length_append, witnessReport, pathReport, List.length_cons,
        step_count, Nat.succ_mul]
      unfold recordHeader PATH_STEP_WORDS at *
      omega
  have size := Nat.mul_le_mul_right (recordHeader + domain.keys.length * PATH_STEP_WORDS) (stored_size h)
  have limit := domain.output
  simp only [successReport, List.size_toArray, List.length_cons]
  unfold REQ_RECORDS at limit
  omega

theorem stored_extend (h : Stored layout root domain r entries)
    (auths : List UInt64) (known : auths ⊆ layout.auths)
    (trail : List DefinitionId) (len : trail.length ≤ domain.keys.length) :
    Stored layout root domain (rememberAll r trail auths) (keepWitnesses entries auths trail) ∧
    ∀ a, a ∈ subjectKeys (keepWitnesses entries auths trail) ↔ a ∈ subjectKeys entries ∨ a ∈ auths := by
  obtain ⟨columns, unique, ext, member⟩ := first_witnesses entries auths trail h.unique
  have paths : ∀ w ∈ keepWitnesses entries auths trail, w.trail.length ≤ domain.keys.length := by
    have old := h.paths
    clear h columns unique member ext
    induction auths generalizing entries with
    | nil => exact old
    | cons a rest ih =>
      apply ih (entries := keepFirst entries a trail) (fun _ ha => known (List.mem_cons_of_mem _ ha))
      intro w hw
      dsimp only [keepFirst] at hw
      split at hw
      · exact old w hw
      · simp only [List.mem_append, List.mem_singleton] at hw
        rcases hw with prior | rfl
        · exact old w prior
        · exact len
  refine ⟨⟨by rw [h.columns]; exact columns, unique, ?_, paths⟩, member⟩
  intro a ha
  exact ((member a).mp ha).elim (fun old => h.known old) (fun fresh => known fresh)

theorem rule_selected (z : WalkStops) (b : Bfs) (h : Stored layout root domain b.r entries)
    (trail : List DefinitionId) (len : trail.length ≤ domain.keys.length)
    (left : b.pp = (trail.map (·.pkg)).toArray) (right : b.pi = (trail.map (·.item)).toArray)
    {eff : DefinitionId} {row : RuleRow} (picked : PickRule layout.rules eff row) :
    RuleRun z layout.words layout.index eff b true (rememberAll b.r trail row.direct) := by
  have count := stored_size h
  have room := domain.room
  have fits := UInt64.toNat_lt GATE_NONE
  obtain ⟨ready, _, check⟩ := packed_handler layout.nodes layout.rules layout.fits layout.ruleRoom
    z.rules eff trail b.r (by omega) (by
      intro rule member
      have bound := layout.handlerRoom rule member
      rw [h.columns]
      simp only [storedColumns, List.size_toArray, List.length_map]
      omega)
  obtain ⟨j, hj, rfl, key, first⟩ := picked
  obtain ⟨run, _⟩ := check j hj key first
  rw [run] at ready
  unfold RuleRun
  rw [left, right]
  exact ⟨run, ready⟩

theorem rule_missing (z : WalkStops) (b : Bfs) (l : GraphLayout)
    {eff : DefinitionId} (missing : eff ∉ l.rules.map RuleRow.id) :
    RuleRun z l.words l.index eff b false b.r := by
  have search := definition_search z.rules.find (l.rules.map RuleRow.id) eff
    (by simpa using l.ruleRoom)
  apply omitted_rule
  simpa only [GraphLayout.index, graphColumns, withNodes, withRules, emptyIndex, Array.empty_append,
    List.map_map, Function.comp_def] using search.2.1.mpr missing

theorem node_selected (z : WalkStops) (l : GraphLayout) (src : DefinitionId)
    {node : NodeRow} (picked : PickNode l.nodes src node) :
    ∃ j, findDefinition z.rules.find l.index.node_pkg l.index.node_item src = j ∧ j ≠ GATE_NONE ∧
      ∃ k : Nat, j.toNat = k ∧ l.nodes[k]? = some node := by
  obtain ⟨j, hj, rfl, key, first⟩ := picked
  have search := definition_search z.rules.find (l.nodes.map (·.id)) src
    (by simpa using l.nodeRoom)
  have same := (search.2.2 j (by simpa)).mpr ⟨by simpa, by
    intro i lt
    simpa using first i lt⟩
  have room := l.nodeRoom
  have bound := UInt64.toNat_lt GATE_NONE
  have fit : j.toUInt64.toNat = j := Nat.mod_eq_of_lt (show j < 2^64 by omega)
  refine ⟨j.toUInt64, ?_, by rw [Ne, ← UInt64.toNat_inj, fit]; omega, j, fit, List.getElem?_eq_getElem hj⟩
  simpa only [GraphLayout.index, graphColumns, withNodes, withRules, emptyIndex, Array.empty_append,
    List.map_map, Function.comp_def] using same

theorem node_missing (z : WalkStops) (l : GraphLayout) (src : DefinitionId)
    (missing : src ∉ l.nodes.map (·.id)) :
    findDefinition z.rules.find l.index.node_pkg l.index.node_item src = GATE_NONE := by
  have search := definition_search z.rules.find (l.nodes.map (·.id)) src (by simpa using l.nodeRoom)
  simpa only [GraphLayout.index, graphColumns, withNodes, withRules, emptyIndex, Array.empty_append,
    List.map_map, Function.comp_def] using search.2.1.mpr missing

def NodeBody (g : Words) (p : UInt64) (node : NodeRow) : Prop :=
  let next := p + 1 + node.direct.length.toUInt64
  DirectWords g p node.direct ∧ at_s g next = node.edges.length.toUInt64 ∧
  node.edges.length < 2^64 ∧ Segment g (next + 1).toNat (node.edges.flatMap GraphEdge.pack)

theorem node_body {g : Words} {p : UInt64} {nodes : List NodeRow}
    (h : Segment g p.toNat (nodes.flatMap NodeRow.pack)) {node : NodeRow}
    {j : Nat} (which : nodes[j]? = some node) :
    ∃ pos, (bodyOffsets NodeRow.pack p.toNat nodes)[j]? = some pos ∧ NodeBody g pos node := by
  induction nodes generalizing p j with
  | nil => simp at which
  | cons first rest ih =>
    simp only [List.flatMap_cons] at h
    obtain ⟨front, tail⟩ := segment_split h
    cases j with
    | zero =>
      simp at which
      subst node
      unfold NodeRow.pack at front
      obtain ⟨direct, edges⟩ := segment_split front
      obtain ⟨_, _, offset, next, _⟩ := direct_offsets direct
      refine ⟨p + definitionWidth, by simp only [bodyOffsets, List.getElem?_cons_zero, offset], ?_⟩
      rw [← next] at edges
      obtain ⟨tags, _⟩ := segment_tail edges
      have bound := segment_bound tags
      have count := (edge_offsets tags).2
      have nd := segment_head (segment_tail (segment_tail direct).1).1
      have atCount : p + definitionWidth + 1 + first.direct.length.toUInt64 = directEnd g p := by
        dsimp only [directEnd]
        rw [show p + definitionWidth = p + 1 + 1 by rw [UInt64.add_assoc]; rfl, nd, UInt64.add_assoc _ 1]
      refine ⟨?_, ?_⟩
      · rw [show p + definitionWidth = p + 1 + 1 by rw [UInt64.add_assoc]; rfl]
        exact (segment_tail (segment_tail direct).1).1
      · rw [atCount]
        exact ⟨segment_head edges, by omega, tags⟩
    | succ j =>
      have step := (node_offsets front).1
      rw [← step] at tail
      simp only [bodyOffsets, List.getElem?_cons_succ, ← step]
      exact ih tail (by simpa using which)

theorem selected_body (z : WalkStops) (l : GraphLayout) (src : DefinitionId)
    {node : NodeRow} (picked : PickNode l.nodes src node) :
    ∃ j, findDefinition z.rules.find l.index.node_pkg l.index.node_item src = j ∧
      j ≠ GATE_NONE ∧ NodeBody l.words (at_c l.index.node_pos j) node := by
  obtain ⟨j, same, valid, k, eq, which⟩ := node_selected z l src picked
  have table : Segment l.words graphStart.toNat (l.nodes.flatMap NodeRow.pack ++ l.rules.flatMap RuleRow.pack) :=
    ⟨l.fits, [l.nodes.length.toUInt64, l.rules.length.toUInt64], [],
      by simp [GraphLayout.words, packGraph], rfl⟩
  obtain ⟨pos, read, result⟩ := node_body (segment_split table).1 which
  have address : at_c l.index.node_pos j = pos := by
    apply word_present
    simp only [GraphLayout.index, graphColumns, withRules, withNodes, emptyIndex, Array.empty_append,
      eq, List.getElem?_toArray]
    exact read
  exact ⟨j, same, valid, address.symm ▸ result⟩

structure LiveState (l : GraphLayout) (root : DefinitionId) (domain : SearchSpace l root)
    (b : Bfs) (ids : List DefinitionId) (parents : List UInt64) (entries : List AuthorityWitness) : Prop where
  visited : Visited (follows l.nodes) root b ids parents
  stored : Stored l root domain b.r entries

variable {b : Bfs} {ids : List DefinitionId} {parents : List UInt64}

theorem update_records (state : LiveState layout root domain b ids parents entries)
    (auths : List UInt64) (known : auths ⊆ layout.auths)
    (trail : List DefinitionId) (len : trail.length ≤ domain.keys.length) :
    LiveState layout root domain { b with r := rememberAll b.r trail auths } ids parents
      (keepWitnesses entries auths trail) := by
  have v := state.visited
  have c := v.columns
  exact ⟨⟨⟨c.packages, c.items, c.ancestors, c.queue⟩, v.tree⟩,
    (stored_extend state.stored auths known trail len).1⟩

theorem update_path (state : LiveState layout root domain b ids parents entries)
    (trail : List DefinitionId) :
    LiveState layout root domain (withTrail b trail) ids parents entries := by
  have v := state.visited
  have c := v.columns
  exact ⟨⟨⟨c.packages, c.items, c.ancestors, c.queue⟩, v.tree⟩, state.stored⟩

theorem update_target (state : LiveState layout root domain b ids parents entries)
    (stop : FindResume) (parent : UInt64) {src target : DefinitionId}
    (idAt : ids[parent.toNat]? = some src) (edge : follows layout.nodes src target) :
    let next := (runEnqueue stop b target parent).2
    next.pp = b.pp ∧ next.pi = b.pi ∧
    ∃ more previous, LiveState layout root domain next more previous entries ∧
      ids <+: more ∧ (∀ d, d ∈ more ↔ d ∈ ids ∨ d = target) := by
  have room := Nat.le_trans (discovery_bound state.visited.tree domain.toGraphDomain) domain.room
  obtain ⟨_, more, previous, seen, ext, cover, _⟩ := next_visit state.visited room stop parent idAt edge
  have same : let next := (runEnqueue stop b target parent).2
              next.pp = b.pp ∧ next.pi = b.pi ∧ next.r = b.r := by
    rw [(emitted_enqueue stop b target parent).1]
    split <;> exact ⟨rfl, rfl, rfl⟩
  exact ⟨same.1, same.2.1, more, previous,
    ⟨seen, by rw [same.2.2]; exact state.stored⟩, ext, cover⟩

-- Keep the exact fault shape alongside failure. For an unresolved
-- edge the note comes from the selected definition, so its host lookup
-- is justified by the note directory for that graph.
inductive GraphFailure (l : GraphLayout) : Words → Prop where
  | indirect : GraphFailure l #[REQ_UNKNOWN_CALLEE]
  | missingNode (src : DefinitionId) (trail : List DefinitionId)
      (absent : src ∉ l.nodes.map (·.id)) (bound : trail.length ≤ GATE_NONE.toNat) :
      GraphFailure l (faultWords (faultHeader REQ_MISSING_NODE src) trail)
  | missingRule (eff : DefinitionId) (trail : List DefinitionId)
      (absent : eff ∉ l.rules.map RuleRow.id) (bound : trail.length ≤ GATE_NONE.toNat) :
      GraphFailure l (faultWords (faultHeader REQ_MISSING_HANDLER_RULE eff) trail)
  | unresolved (src : DefinitionId) (note : UInt64) (trail : List DefinitionId)
      (edge : ∃ node, PickNode l.nodes src node ∧ GraphEdge.unresolved note ∈ node.edges)
      (bound : trail.length ≤ GATE_NONE.toNat) :
      GraphFailure l (faultWords ((faultHeader unresolvedTag src).push note) trail)

def BadReport (result : Words × Bfs) := sq result.1 REQ_CODE.toUInt64 ≠ REQ_OK

def EdgesValid (rules : List RuleRow) (edges : List GraphEdge) : Prop :=
  ∀ e ∈ edges, edgeValid rules e

def AfterEdges (l : GraphLayout) (root : DefinitionId) (domain : SearchSpace l root)
    (z : WalkStops) (rounds : Nat) (head : UInt64) (claim : Words × Bfs → Prop)
    (ids : List DefinitionId) (entries : List AuthorityWitness) (edges : List GraphEdge) : Prop :=
  ∀ {post more previous final}, LiveState l root domain post more previous final →
    EdgesValid l.rules edges → ids <+: more →
    (∀ d, d ∈ more ↔ d ∈ ids ∨ d ∈ edges.filterMap graphTarget) →
    (∀ a, a ∈ subjectKeys final ↔ a ∈ subjectKeys entries ∨ edgeNeeds l.rules edges a) →
    ∃ result, QueueRun z rounds l.words l.index head post result ∧ claim result

theorem prefix_keeps {α : Type} {xs ys : List α} (ext : xs <+: ys) {i : Nat} {a : α}
    (atId : xs[i]? = some a) : ys[i]? = some a := by
  obtain ⟨tail, eq⟩ := ext
  rw [← eq, List.getElem?_append_left (List.getElem?_eq_some_iff.mp atId).choose]
  exact atId

theorem call_needs (rules : List RuleRow) (target : DefinitionId) (rest : List GraphEdge) (a : UInt64) :
    edgeNeeds rules (.call target :: rest) a ↔ edgeNeeds rules rest a := by
  simp [edgeNeeds]

theorem handler_needs {rules : List RuleRow} {eff : DefinitionId} {rule : RuleRow}
    (choice : PickRule rules eff rule) (target : DefinitionId) (rest : List GraphEdge) (a : UInt64) :
    edgeNeeds rules (.handler eff target :: rest) a ↔ a ∈ rule.direct ∨ edgeNeeds rules rest a := by
  constructor
  · rintro ⟨k, t, r, member, picked, want⟩
    rcases List.mem_cons.mp member with first | later
    · cases first
      exact Or.inl ((selected_unique picked choice) ▸ want)
    · exact Or.inr ⟨k, t, r, later, picked, want⟩
  · rintro (direct | ⟨k, t, r, later, picked, want⟩)
    · exact ⟨eff, target, rule, by simp, choice, direct⟩
    · exact ⟨k, t, r, List.mem_cons_of_mem _ later, picked, want⟩

theorem handler_absent {rules : List RuleRow} {eff : DefinitionId}
    (missing : eff ∉ rules.map RuleRow.id) (target : DefinitionId) :
    ¬ edgeValid rules (.handler eff target) := by
  rintro ⟨_, picked⟩
  exact missing (selected_member picked).2

theorem call_tail {z : WalkStops} {rounds : Nat} {head : UInt64} {claim : Words × Bfs → Prop}
    {target : DefinitionId} {rest : List GraphEdge} {more : List DefinitionId}
    (done : AfterEdges layout root domain z rounds head claim ids entries (.call target :: rest))
    (ext : ids <+: more) (cover : ∀ d, d ∈ more ↔ d ∈ ids ∨ d = target) :
    AfterEdges layout root domain z rounds head claim more entries rest := by
  intro post final previous rows state valid later targets keys
  apply done state _ (ext.trans later)
  · intro d
    rw [targets, cover]
    simp [graphTarget, or_assoc]
  · intro a
    rw [keys, call_needs]
  · intro e member
    rcases List.mem_cons.mp member with rfl | tail
    · exact True.intro
    · exact valid e tail

theorem handler_tail {z : WalkStops} {rounds : Nat} {head : UInt64} {claim : Words × Bfs → Prop}
    {eff target : DefinitionId} {rest : List GraphEdge} {more : List DefinitionId}
    {rule : RuleRow} {new : List AuthorityWitness}
    (done : AfterEdges layout root domain z rounds head claim ids entries (.handler eff target :: rest))
    (picked : PickRule layout.rules eff rule)
    (ext : ids <+: more) (cover : ∀ d, d ∈ more ↔ d ∈ ids ∨ d = target)
    (added : ∀ a, a ∈ subjectKeys new ↔ a ∈ subjectKeys entries ∨ a ∈ rule.direct) :
    AfterEdges layout root domain z rounds head claim more new rest := by
  intro post final previous rows state valid later targets keys
  apply done state _ (ext.trans later)
  · intro d
    rw [targets, cover]
    simp [graphTarget, or_assoc]
  · intro a
    rw [keys, added, handler_needs picked, or_assoc]
  · intro e member
    rcases List.mem_cons.mp member with rfl | tail
    · exact ⟨rule, picked⟩
    · exact valid e tail

theorem fault_bad (tag : UInt64) (invalid : tag ≠ REQ_OK) (src : DefinitionId)
    (trail : List DefinitionId) (b : Bfs) :
    BadReport (faultWords (faultHeader tag src) trail, b) := by
  have code : sq (faultWords (faultHeader tag src) trail) REQ_CODE.toUInt64 = tag :=
    word_present (by simp [faultWords, faultHeader, REQ_CODE])
  exact fun eq => invalid (code.symm.trans eq)

theorem unresolved_bad (src : DefinitionId) (note : UInt64)
    (trail : List DefinitionId) (b : Bfs) :
    BadReport (faultWords ((faultHeader unresolvedTag src).push note) trail, b) := by
  have code : sq (faultWords ((faultHeader unresolvedTag src).push note) trail) REQ_CODE.toUInt64 =
      unresolvedTag := word_present (by simp [faultWords, faultHeader, REQ_CODE])
  exact fun eq => (by decide : unresolvedTag ≠ REQ_OK) (code.symm.trans eq)

theorem process_edges (state : LiveState layout root domain b ids parents entries)
    (z : WalkStops) (rounds : Nat) (head parent : UInt64) (src : DefinitionId)
    (idAt : ids[parent.toNat]? = some src) (trail : List DefinitionId)
    (len : trail.length ≤ domain.keys.length)
    (left : b.pp = (trail.map (·.pkg)).toArray) (right : b.pi = (trail.map (·.item)).toArray)
    (es : List GraphEdge) (i n pos : UInt64) (room : i.toNat + es.length = n.toNat)
    (packed : Segment layout.words pos.toNat (es.flatMap GraphEdge.pack))
    (links : ∀ d ∈ es.filterMap graphTarget, follows layout.nodes src d)
    (rows : ∀ e ∈ es, ∃ node, PickNode layout.nodes src node ∧ e ∈ node.edges)
    (claim : Words × Bfs → Prop)
    (bad : ∀ e ∈ es, ¬edgeValid layout.rules e → ∀ result, BadReport result → GraphFailure layout result.1 → claim result)
    (done : AfterEdges layout root domain z rounds head claim ids entries es) :
    ∃ result, EdgeRun z (scanQueue z rounds) layout.words layout.index es.length
      i n pos head parent src b result ∧ claim result := by
  induction es generalizing i pos b ids parents entries with
  | nil =>
    obtain ⟨result, queue, good⟩ := done state (by simp [EdgesValid]) (by simp) (by simp)
      (by simp [edgeNeeds])
    have last : ¬ i < n := by simp [UInt64.lt_iff_toNat_lt, ← room]
    exact ⟨result, edge_done z _ _ _ i n pos head parent src b result last queue.1 queue.2, good⟩
  | cons e rest ih =>
    rw [List.length_cons] at room
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have nextRoom : (i + 1).toNat + rest.length = n.toNat := by rw [index_next more]; omega
    rw [List.flatMap_cons] at packed
    obtain ⟨front, tail⟩ := segment_split packed
    have bound := segment_bound front
    have short : trail.length < 2^64 := Nat.lt_of_le_of_lt (Nat.le_trans len domain.room) (UInt64.toNat_lt _)
    have fromRow := rows e (by simp)
    have remaining := fun e' h => rows e' (List.mem_cons_of_mem _ h)
    have badTail := fun e' h => bad e' (List.mem_cons_of_mem _ h)
    have invalid := bad e (by simp)
    cases e with
    | unresolved note =>
      exact ⟨_, unknown_edge z _ _ _ rest.length i n pos head parent src b note more front
        trail short left right, invalid (fun h => h) _ (unresolved_bad src note trail b)
          (.unresolved src note trail fromRow (Nat.le_trans len domain.room))⟩
    | call target =>
      have next : (pos + callWidth).toNat = pos.toNat + (GraphEdge.call target).pack.length := by
        rw [UInt64.toNat_add, show callWidth.toNat = (GraphEdge.call target).pack.length from rfl,
          Nat.mod_eq_of_lt bound]
      rw [← next] at tail
      have link := links target (by simp [graphTarget])
      obtain ⟨pkg, item, _, _, updated, ext, cover⟩ := update_target state z.rules.find parent idAt link
      obtain ⟨result, run, good⟩ := ih updated (prefix_keeps ext idAt) (pkg.trans left)
        (item.trans right) _ _ nextRoom tail (fun d h => links d (by simp [graphTarget, h]))
        remaining badTail (call_tail done ext cover)
      exact ⟨result, call_edge z _ _ _ rest.length i n pos head parent src target b result more front run, good⟩
    | handler eff target =>
      rcases select_row layout.rules RuleRow.id eff with missing | ⟨rule, picked⟩
      · exact ⟨_, handler_fault z _ _ _ rest.length i n pos head parent src eff target b more front
          trail short left right (rule_missing z b layout missing), invalid (handler_absent missing target) _
            (fault_bad REQ_MISSING_HANDLER_RULE (by decide) eff trail b)
            (.missingRule eff trail missing (Nat.le_trans len domain.room))⟩
      have next : (pos + handlerWidth).toNat = pos.toNat + (GraphEdge.handler eff target).pack.length := by
        rw [UInt64.toNat_add, show handlerWidth.toNat = (GraphEdge.handler eff target).pack.length from rfl,
          Nat.mod_eq_of_lt bound]
      rw [← next] at tail
      have known := layout.handler rule (selected_member picked).1
      have added := (stored_extend state.stored rule.direct known trail len).2
      have records := update_records state rule.direct known trail len
      have link := links target (by simp [graphTarget])
      obtain ⟨pkg, item, _, _, updated, ext, cover⟩ := update_target records z.rules.find parent idAt link
      obtain ⟨result, run, good⟩ := ih updated (prefix_keeps ext idAt) (pkg.trans left)
        (item.trans right) _ _ nextRoom tail (fun d h => links d (by simp [graphTarget, h]))
        remaining badTail (handler_tail done picked ext cover added)
      exact ⟨result, handler_found z _ _ _ rest.length i n pos head parent src eff target b _ result
        more front (rule_selected z b state.stored trail len left right picked) run, good⟩

theorem selected_iff {α : Type} {rows : List α} {id : α → DefinitionId} {key : DefinitionId}
    {row : α} (picked : Selected rows id key row) (p : α → Prop) :
    (∃ r, Selected rows id key r ∧ p r) ↔ p row := by
  constructor
  · rintro ⟨r, choice, valid⟩
    exact (selected_unique choice picked) ▸ valid
  · exact fun valid => ⟨row, picked, valid⟩

def AfterNode (l : GraphLayout) (root : DefinitionId) (domain : SearchSpace l root)
    (z : WalkStops) (rounds : Nat) (head : UInt64) (claim : Words × Bfs → Prop)
    (ids : List DefinitionId) (entries : List AuthorityWitness) (src : DefinitionId) : Prop :=
  ∀ {post more previous final}, LiveState l root domain post more previous final →
    nodeValid l.nodes l.rules src → ids <+: more →
    (∀ d, d ∈ more ↔ d ∈ ids ∨ follows l.nodes src d) →
    (∀ a, a ∈ subjectKeys final ↔ a ∈ subjectKeys entries ∨ nodeNeeds l.nodes l.rules src a) →
    ∃ result, QueueRun z rounds l.words l.index head post result ∧ claim result

theorem process_node (state : LiveState layout root domain b ids parents entries)
    (z : WalkStops) (rounds : Nat) (head parent : UInt64) (src : DefinitionId)
    (idAt : ids[parent.toNat]? = some src) (trail : List DefinitionId)
    (len : trail.length ≤ domain.keys.length)
    (left : b.pp = (trail.map (·.pkg)).toArray) (right : b.pi = (trail.map (·.item)).toArray)
    {node : NodeRow} (picked : PickNode layout.nodes src node) (claim : Words × Bfs → Prop)
    (bad : ¬nodeValid layout.nodes layout.rules src → ∀ result, BadReport result → GraphFailure layout result.1 → claim result)
    (done : AfterNode layout root domain z rounds head claim ids entries src) :
    ∃ j result, findDefinition z.rules.find layout.index.node_pkg layout.index.node_item src = j ∧
      j ≠ GATE_NONE ∧ NodeRun z (scanQueue z rounds) layout.words layout.index head parent j src b result ∧
      claim result := by
  obtain ⟨j, found, hit, direct, count, edgeSize, packed⟩ := selected_body z layout src picked
  have known := layout.direct node (selected_member picked).1
  have space : b.r.auth.size + node.direct.length < 2^64 := by
    have bound := layout.directRoom node (selected_member picked).1
    have size := stored_size state.stored
    rw [state.stored.columns]
    simp only [storedColumns, List.size_toArray, List.length_map]
    omega
  have short : trail.length < 2^64 := Nat.lt_of_le_of_lt (Nat.le_trans len domain.room) (UInt64.toNat_lt _)
  have added := (stored_extend state.stored node.direct known trail len).2
  have records := update_records state node.direct known trail len
  have fits : node.edges.length.toUInt64.toNat = node.edges.length := by
    simpa [Nat.toUInt64_eq] using Nat.mod_eq_of_lt edgeSize
  have tail : AfterEdges layout root domain z rounds head claim ids
      (keepWitnesses entries node.direct trail) node.edges := by
    intro post more previous final updated valid ext targets keys
    apply done updated ⟨node, picked, valid⟩ ext
    · intro d
      rw [targets, follows, selected_iff picked]
    · intro a
      rw [keys, added, nodeNeeds, selected_iff picked, or_assoc]
  have invalid : ∀ e ∈ node.edges, ¬edgeValid layout.rules e → ∀ result, BadReport result → GraphFailure layout result.1 → claim result := by
    intro e member invalid
    apply bad
    intro valid
    rw [nodeValid, selected_iff picked] at valid
    exact invalid (valid e member)
  obtain ⟨result, run, good⟩ := process_edges records z rounds head parent src idAt trail len
    left right node.edges 0 node.edges.length.toUInt64 _ (by simp [fits]) packed
    (fun _ h => ⟨node, picked, h⟩) (fun _ h => ⟨node, picked, h⟩) claim invalid tail
  refine ⟨j, result, found, hit, node_direct z _ _ _ head parent j src b result trail node.direct
    left right short space direct ?_, good⟩
  rw [count, fits]
  exact run

def Complete (l : GraphLayout) (root : DefinitionId) : Prop :=
  ∀ src, ReachableId (follows l.nodes) root src → nodeValid l.nodes l.rules src

def Required (l : GraphLayout) (root : DefinitionId) (seeds : List UInt64) (a : UInt64) : Prop :=
  a ∈ seeds ∨ ∃ src, ReachableId (follows l.nodes) root src ∧ nodeNeeds l.nodes l.rules src a

def SearchOutcome (l : GraphLayout) (root : DefinitionId) (seeds : List UInt64)
    (result : Words × Bfs) : Prop :=
  (¬Complete l root ∧ BadReport result ∧ GraphFailure l result.1) ∨
  (Complete l root ∧ ∃ entries, result.1 = successReport entries ∧ result.2.r = storedColumns entries ∧
    (successReport entries).size < 2^64 ∧ (subjectKeys entries).Nodup ∧
    ∀ a, a ∈ subjectKeys entries ↔ Required l root seeds a)

structure Progress (l : GraphLayout) (seeds : List UInt64) (head : Nat)
    (ids : List DefinitionId) (entries : List AuthorityWitness) : Prop where
  processed : Processed (follows l.nodes) ids head
  clean : ∀ i < head, ∀ src, ids[i]? = some src → nodeValid l.nodes l.rules src
  records : ∀ a, a ∈ subjectKeys entries ↔ a ∈ seeds ∨
    ∃ i < head, ∃ src, ids[i]? = some src ∧ nodeNeeds l.nodes l.rules src a

variable {seeds : List UInt64}

theorem progress_advance {head : Nat} {src : DefinitionId} {more : List DefinitionId}
    {final : List AuthorityWitness} (progress : Progress layout seeds head ids entries)
    (idAt : ids[head]? = some src) (valid : nodeValid layout.nodes layout.rules src)
    (ext : ids <+: more) (cover : ∀ d, d ∈ more ↔ d ∈ ids ∨ follows layout.nodes src d)
    (added : ∀ a, a ∈ subjectKeys final ↔ a ∈ subjectKeys entries ∨ nodeNeeds layout.nodes layout.rules src a) :
    Progress layout seeds (head + 1) more final := by
  have same : ∀ i < head + 1, more[i]? = ids[i]? := by
    have pos := (List.getElem?_eq_some_iff.mp idAt).choose
    obtain ⟨tail, eq⟩ := ext
    intro i lt
    rw [← eq, List.getElem?_append_left (by omega)]
  constructor
  · intro i lt key atKey dst edge
    rw [same i lt] at atKey
    apply (cover dst).mpr
    rcases Nat.lt_or_eq_of_le (Nat.le_of_lt_succ lt) with early | rfl
    · exact .inl (progress.processed i early key atKey dst edge)
    · rw [idAt] at atKey
      cases atKey
      exact .inr edge
  · intro i lt key atKey
    rw [same i lt] at atKey
    rcases Nat.lt_or_eq_of_le (Nat.le_of_lt_succ lt) with early | rfl
    · exact progress.clean i early key atKey
    · rw [idAt] at atKey
      cases atKey
      exact valid
  · intro a
    rw [added, progress.records]
    constructor
    · rintro ((seed | ⟨i, lt, key, atKey, need⟩) | need)
      · exact .inl seed
      · exact .inr ⟨i, Nat.lt_succ_of_lt lt, key, prefix_keeps ext atKey, need⟩
      · exact .inr ⟨head, by omega, src, prefix_keeps ext idAt, need⟩
    · rintro (seed | ⟨i, lt, key, atKey, need⟩)
      · exact .inl (.inl seed)
      rw [same i lt] at atKey
      rcases Nat.lt_or_eq_of_le (Nat.le_of_lt_succ lt) with early | rfl
      · exact .inl (.inr ⟨i, early, key, atKey, need⟩)
      · rw [idAt] at atKey
        cases atKey
        exact .inr need

theorem progress_exit (state : LiveState layout root domain b ids parents entries)
    (head : UInt64) (progress : Progress layout seeds head.toNat ids entries)
    (exit : ¬ head < b.q.size.toUInt64) :
    SearchOutcome layout root seeds (successReport entries, b) := by
  have all := queue_complete state.visited domain.toGraphDomain head progress.processed exit
  have room := Nat.le_trans (discovery_bound state.visited.tree domain.toGraphDomain) domain.room
  rw [(queue_head state.visited.columns room head).1] at exit
  have upto : ∀ key, ReachableId (follows layout.nodes) root key ↔
      ∃ i < head.toNat, ids[i]? = some key := by
    intro key
    rw [← all, List.mem_iff_getElem?]
    constructor
    · rintro ⟨i, atKey⟩
      have pos := (List.getElem?_eq_some_iff.mp atKey).choose
      exact ⟨i, by omega, atKey⟩
    · rintro ⟨i, _, atKey⟩
      exact ⟨i, atKey⟩
  refine .inr ⟨?_, entries, rfl, state.stored.columns, stored_room state.stored, state.stored.unique, ?_⟩
  · intro key reachable
    obtain ⟨i, lt, atKey⟩ := (upto key).mp reachable
    exact progress.clean i lt key atKey
  · intro a
    rw [progress.records, Required]
    apply or_congr Iff.rfl
    constructor
    · rintro ⟨i, lt, src, atKey, need⟩
      exact ⟨src, (upto src).mpr ⟨i, lt, atKey⟩, need⟩
    · rintro ⟨src, reachable, need⟩
      obtain ⟨i, lt, atKey⟩ := (upto src).mp reachable
      exact ⟨i, lt, src, atKey, need⟩

theorem walk_complete (z : WalkStops) (rounds : Nat)
    (state : LiveState layout root domain b ids parents entries)
    (head : UInt64) (progress : Progress layout seeds head.toNat ids entries)
    (enough : domain.keys.length - head.toNat < rounds) :
    ∃ result, QueueRun z rounds layout.words layout.index head b result ∧
      SearchOutcome layout root seeds result := by
  induction rounds generalizing head b ids parents entries with
  | zero => omega
  | succ rounds ih =>
    by_cases live : head < b.q.size.toUInt64
    · have bound := discovery_bound state.visited.tree domain.toGraphDomain
      have room := Nat.le_trans bound domain.room
      obtain ⟨lt, read⟩ := queue_head state.visited.columns room head
      have pos := lt.mp live
      let src := ids[head.toNat]
      have idAt : ids[head.toNat]? = some src := List.getElem?_eq_getElem pos
      obtain ⟨qi, pkg, item⟩ := read src idAt
      obtain ⟨trail, _, _, short, path, ready⟩ := emitted_path state.visited room z.paths idAt
      have pathReady : PathReady z b head trail := ⟨path, ready⟩
      have len : trail.length ≤ domain.keys.length := by omega
      have bad : ¬nodeValid layout.nodes layout.rules src → ∀ result, BadReport result → GraphFailure layout result.1 →
          SearchOutcome layout root seeds result := by
        intro invalid result fault details
        exact .inl ⟨fun complete => invalid (complete src
          (discovery_sound state.visited.tree src (List.mem_iff_getElem?.mpr ⟨_, idAt⟩))), fault, details⟩
      rcases select_row layout.nodes (·.id) src with missing | ⟨node, picked⟩
      · have fits : trail.length < 2^64 := Nat.lt_of_le_of_lt (Nat.le_trans len domain.room) (UInt64.toNat_lt _)
        have fault := missing_node z.push (withTrail b trail) layout.words src trail fits rfl rfl
        have invalid : ¬nodeValid layout.nodes layout.rules src := by
          rintro ⟨_, selected, _⟩
          exact missing (selected_member selected).2
        exact ⟨_, queue_visit z rounds _ _ head b _ src trail live qi pkg item pathReady _
          (node_missing z layout src missing) (fun _ => fault) (fun ne => False.elim (ne rfl)),
          bad invalid _ (fault_bad REQ_MISSING_NODE (by decide) src trail _)
          (.missingNode src trail missing (Nat.le_trans len domain.room))⟩
      have done : AfterNode layout root domain z rounds (head + 1)
          (SearchOutcome layout root seeds) ids entries src := by
        intro post more previous final updated valid ext cover added
        apply ih updated
        · rw [index_next live]
          exact progress_advance progress idAt valid ext cover added
        · rw [index_next live]
          omega
      obtain ⟨j, result, found, hit, run, outcome⟩ := process_node (update_path state trail)
        z rounds (head + 1) head src idAt trail len rfl rfl picked _ bad done
      exact ⟨result, queue_visit z rounds _ _ head b _ src trail live qi pkg item pathReady j found
        (fun eq => False.elim (hit eq)) (fun _ => run), outcome⟩
    · exact ⟨_, queue_exit z rounds _ _ head b entries (UInt64.not_lt.mp live) state.stored.columns
        (stored_room state.stored), progress_exit state head progress live⟩

theorem cleared_storage (b : Bfs) (space : SearchSpace layout root) :
    Stored layout root space (bfs_clear b).2.r [] := by
  exact ⟨rfl, by simp [subjectKeys], by simp [subjectKeys], by simp⟩

theorem walk_start (z : WalkStops) (rounds : Nat) (b : Bfs)
    (empty : QueueColumns b [] []) (stored : Stored layout root domain b.r entries)
    (keys : ∀ a, a ∈ subjectKeys entries ↔ a ∈ seeds)
    (enough : domain.keys.length < rounds) :
    ∃ result, QueueRun z rounds layout.words layout.index 0 (queueRoot z b root) result ∧
      SearchOutcome layout root seeds result := by
  obtain ⟨eq, columns⟩ := (enqueue_first empty (by simp) z.rules.find root GATE_NONE).2 (by simp)
  have state : LiveState layout root domain (queueRoot z b root) [root] [GATE_NONE] entries :=
    ⟨⟨columns, .start⟩, by rw [queueRoot, eq]; exact stored⟩
  apply walk_complete z rounds state
  · exact ⟨by simp [Processed], by simp, by simpa using keys⟩
  · simpa using enough

-- Inputs use actual operation words. Missing root rules and indirect
-- operations fault before a queue is needed, so require no search space.
inductive OperationSpec (l : GraphLayout) (rounds : Nat) :
    UInt64 → UInt64 → UInt64 → UInt64 → UInt64 → Prop → (UInt64 → Prop) → Prop where
  | indirect (a i c d : UInt64) :
      OperationSpec l rounds AUTH_OP_INDIRECT a i c d False (fun _ => False)
  | missing (eff src : DefinitionId) (absent : eff ∉ l.rules.map RuleRow.id) :
      OperationSpec l rounds AUTH_OP_HANDLER eff.pkg eff.item src.pkg src.item False (fun _ => False)
  | use (src : DefinitionId) (c d : UInt64) (space : SearchSpace l src)
      (enough : space.keys.length < rounds) :
      OperationSpec l rounds AUTH_OP_USE src.pkg src.item c d (Complete l src) (Required l src [])
  | handler (eff src : DefinitionId) (rule : RuleRow) (picked : PickRule l.rules eff rule)
      (space : SearchSpace l src) (enough : space.keys.length < rounds) :
      OperationSpec l rounds AUTH_OP_HANDLER eff.pkg eff.item src.pkg src.item
        (Complete l src) (Required l src rule.direct)

def LookupOutcome (l : GraphLayout) (valid : Prop) (needs : UInt64 → Prop) (reqs : Words) : Prop :=
  (sq reqs REQ_CODE.toUInt64 = REQ_OK ↔ valid) ∧ (¬valid → GraphFailure l reqs) ∧
  (valid → ∃ entries, reqs = successReport entries ∧ reqs.size < 2^64 ∧
    (sq reqs countField).toNat = (subjectKeys entries).length ∧
    PackedRecords reqs firstRecord.toNat (subjectKeys entries) ∧
    (subjectKeys entries).Nodup ∧ ∀ a, a ∈ subjectKeys entries ↔ needs a)

theorem walk_outcome (z : ReportStops) {result : Words × Bfs}
    (outcome : SearchOutcome layout root seeds result) :
    LookupOutcome layout (Complete layout root) (Required layout root seeds) result.1 := by
  rcases outcome with ⟨invalid, bad, details⟩ | ⟨valid, entries, eq, stored, fits, unique, keys⟩
  · exact ⟨iff_of_false bad invalid, fun _ => details, fun h => False.elim (invalid h)⟩
  obtain ⟨_, success, ok, count, encoded, _⟩ := success_records z layout.words result.2 entries stored fits
  rw [success] at ok count encoded
  rw [eq]
  exact ⟨iff_of_true ok valid, fun invalid => False.elim (invalid valid),
    fun _ => ⟨entries, rfl, fits, count, encoded, unique, keys⟩⟩

variable {rounds : Nat} {kind a i c d : UInt64} {valid : Prop} {needs : UInt64 → Prop}

theorem lookup_complete (z : WalkStops) (b : Bfs)
    (op : OperationSpec layout rounds kind a i c d valid needs) :
    ∃ result, LookupRun z rounds layout.words layout.index b kind a i c d result ∧
      LookupOutcome layout valid needs result.1 := by
  cases op with
  | indirect a i c d =>
    exact ⟨_, lookup_indirect z rounds _ _ b a i c d, iff_of_false
      (by decide : sq #[REQ_UNKNOWN_CALLEE] REQ_CODE.toUInt64 ≠ REQ_OK) id, fun _ => .indirect,
      fun h => False.elim h⟩
  | missing eff src absent =>
    have code : sq #[REQ_MISSING_HANDLER_RULE, eff.pkg, eff.item, 0] REQ_CODE.toUInt64 =
        REQ_MISSING_HANDLER_RULE := word_present (by simp [REQ_CODE])
    have bad := fun h => (by decide : REQ_MISSING_HANDLER_RULE ≠ REQ_OK) (code.symm.trans h)
    exact ⟨_, lookup_missing z rounds _ _ b eff src (rule_missing z _ layout absent),
      iff_of_false bad id, fun _ => .missingRule eff [] absent (by simp), fun h => False.elim h⟩
  | use src c d space enough =>
    obtain ⟨result, run, outcome⟩ := walk_start (seeds := []) z rounds _ (empty_queue b)
      (cleared_storage b space) (by simp [subjectKeys]) enough
    exact ⟨result, lookup_use z rounds _ _ b src c d result run, walk_outcome z.reports outcome⟩
  | handler eff src rule picked space enough =>
    have empty := cleared_storage b space
    have known := layout.handler rule (selected_member picked).1
    obtain ⟨stored, keys⟩ := stored_extend empty rule.direct known [] (by simp)
    let start := { (bfs_clear b).2 with r := rememberAll (bfs_clear b).2.r [] rule.direct }
    have columns : QueueColumns start [] [] := ⟨rfl, rfl, rfl, rfl⟩
    obtain ⟨result, run, outcome⟩ := walk_start (seeds := rule.direct) z rounds start columns stored
      (by simpa [subjectKeys] using keys) enough
    exact ⟨result, lookup_handler z rounds _ _ b eff src _ result
      (rule_selected z _ empty [] (by simp) rfl rfl picked) run, walk_outcome z.reports outcome⟩

theorem emitted_graph (z : WalkStops) (idx : IndexStops)
    (op : OperationSpec layout rounds kind a i c d valid needs) :
    let reqs := graphRequirements z idx rounds layout.words kind a i c d
    Sufficient (fun f => «requirements$fuel» f layout.words kind a i c d) reqs ∧
      LookupOutcome layout valid needs reqs := by
  obtain ⟨result, run, outcome⟩ := lookup_complete z bfs_new op
  have index : indexed idx layout.words = layout.index :=
    packed_index idx layout.nodes layout.rules layout.fits
  rw [← index] at run
  obtain ⟨answer, ready⟩ := emitted_requirements z idx rounds _ kind a i c d result run
  dsimp only
  rw [answer]
  exact ⟨ready, outcome⟩

def searchCalls (l : GraphLayout) (z : WalkStops) (n : Nat) : GraphCalls :=
  ⟨fun _ => l.index, lookupGraph z n⟩

def RowSpec (l : GraphLayout) (n : Nat) (x : Words) (row : UInt64)
    (ok : Prop) (wanted : UInt64 → Prop) :=
  OperationSpec l n (wd x (row + opKind)) (wd x (row + opA)) (wd x (row + opB))
    (wd x (row + opC)) (wd x (row + opD)) ok wanted

theorem row_outcome (z : WalkStops) (s : Scratch) {x : Words} {row : UInt64}
    (op : RowSpec layout rounds x row valid needs) :
    let graph := searchCalls layout z rounds
    LookupReady graph layout.words x row s ∧
      LookupOutcome layout valid needs (graphAnswer graph layout.words layout.index x row s).1 := by
  obtain ⟨result, ⟨answer, ready⟩, outcome⟩ := lookup_complete z s.bfs op
  rw [← answer] at ready outcome
  exact ⟨ready, outcome⟩

-- Host-side assumptions concern the input origins and permissions for
-- declaratively reachable authorities only. No graph answers are assumed.
structure RowOrigins (t : AuthorityTable) (x : Words) (rows : Array ExpansionRow)
    (row : UInt64) (wanted : UInt64 → Prop) where
  origins : List UInt64
  room : origins.length = (wd x (row + originCount)).toNat
  read : ∀ k id, origins[k]? = some id → x[row.toNat + firstOrigin.toNat + k]? = some id
  valid : ∀ id ∈ origins, ∀ key, wanted key → Recorded t x rows id key

theorem graph_gate {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow} {ops : List UInt64}
    (tab : ExpansionTable x rows) (table : OperationTable x ops)
    (z : GateStops) (idx : IndexStops) (stops : WalkStops) (l : GraphLayout) (n : Nat)
    (inputs : ∀ row ∈ ops, wd x (row + originCount) ≠ 0 →
      ∃ ok wanted, RowSpec l n x row ok wanted ∧ (ok → Nonempty (RowOrigins t x rows row wanted))) :
    let graph := searchCalls l stops n
    Sufficient (fun f => «fg_gate$fuel» f l.words x) (runGate z graph l.words x) ∧
    GateTrace t rows graph l.words x ops 0 initialScratch (stampRows rows.toList 0 #[])
      (runGate z graph l.words x) := by
  apply indexed_gate tab table z idx (lookupGraph stops n) l.nodes l.rules l.fits
  · intro row member generated s
    obtain ⟨_, _, op, _⟩ := inputs row member generated
    exact (row_outcome stops s op).1
  · intro row member generated s
    obtain ⟨_, _, op, origins⟩ := inputs row member generated
    obtain ⟨ok, _, records⟩ := (row_outcome stops s op).2
    intro reqs success
    have valid := ok.mp success
    obtain ⟨input⟩ := origins valid
    obtain ⟨entries, _, size, count, encoded, _, keys⟩ := records valid
    exact ⟨⟨input.origins, subjectKeys entries, input.room, input.read, count, encoded, size,
      fun id found key needed => input.valid id found key ((keys key).mp needed)⟩⟩

end Vesper.ForgeCorrespondence

namespace Vesper.ForgeCorrespondence
open TableEquations
open ForgeHost

-- The standard library supplies the distinct ordered sequence from
-- BTreeSet. Binary search may choose any matching index, necessarily
-- unique on that sequence, and reports absence for an unknown key.
structure Dictionary (α : Type) where
  keys : List α
  unique : keys.Nodup
  room : keys.length ≤ GATE_NONE.toNat
  search : α → Option Nat
  hit : ∀ a i, search a = some i → keys[i]? = some a
  miss : ∀ a, search a = none → a ∉ keys

variable {α β : Type}

def Dictionary.index (t : Dictionary α) (a : α) : UInt64 :=
  (t.search a).map Nat.toUInt64 |>.getD GATE_NONE

theorem search_hit (t : Dictionary α) (a : α) (known : a ∈ t.keys) :
    t.index a ≠ GATE_NONE ∧ t.keys[(t.index a).toNat]? = some a := by
  unfold Dictionary.index
  cases found : t.search a with
  | none => exact False.elim (t.miss a found known)
  | some i =>
    have atKey := t.hit a i found
    have pos := (List.getElem?_eq_some_iff.mp atKey).choose
    have room := t.room
    have fits := UInt64.toNat_lt GATE_NONE
    have cast : i.toUInt64.toNat = i := Nat.mod_eq_of_lt (show i < 2^64 by omega)
    simp only [Option.map_some, Option.getD_some]
    rw [Ne, ← UInt64.toNat_inj, cast]
    exact ⟨by omega, atKey⟩

theorem search_absent (t : Dictionary α) (a : α) :
    t.index a = GATE_NONE ↔ a ∉ t.keys := by
  constructor
  · intro eq known
    exact (search_hit t a known).1 eq
  · intro missing
    unfold Dictionary.index
    cases found : t.search a with
    | some i => exact False.elim (missing (List.mem_iff_getElem?.mpr ⟨i, t.hit a i found⟩))
    | none => rfl

theorem search_exact (t : Dictionary α) (a : α) (known : a ∈ t.keys) (other : α) :
    t.index other = t.index a ↔ other = a := by
  constructor
  · intro eq
    have present := search_hit t a known
    have seen : other ∈ t.keys := by
      apply Classical.byContradiction
      exact fun h => present.1 (eq.symm.trans ((search_absent t other).mpr h))
    have read := (search_hit t other seen).2
    rw [eq, present.2] at read
    exact (Option.some.inj read).symm
  · exact fun eq => congrArg t.index eq

theorem search_position (t : Dictionary α) {a : α} {i : UInt64}
    (atKey : t.keys[i.toNat]? = some a) : t.index a = i := by
  have known := List.mem_iff_getElem?.mpr ⟨_, atKey⟩
  have read := (search_hit t a known).2
  obtain ⟨lt, key⟩ := List.getElem?_eq_some_iff.mp atKey
  obtain ⟨pos, found⟩ := List.getElem?_eq_some_iff.mp read
  rw [← UInt64.toNat_inj]
  exact t.unique.getElem_inj.mp (found.trans key.symm)

theorem interned_keys (t : Dictionary α) (keys : List α) (present : keys ⊆ t.keys) (id : UInt64) :
    id ∈ keys.map t.index ↔ ∃ a ∈ keys, t.keys[id.toNat]? = some a := by
  rw [List.mem_map]
  constructor
  · rintro ⟨a, mem, rfl⟩
    exact ⟨a, mem, (search_hit t a (present mem)).2⟩
  · rintro ⟨a, mem, atKey⟩
    exact ⟨a, mem, search_position t atKey⟩

structure Numbering (α β : Type) where
  auths : Dictionary α
  effects : Dictionary β
  effect : α → β
  exactEffects : ∀ e, e ∈ effects.keys ↔ ∃ a ∈ auths.keys, effect a = e

def Numbering.authEffects (t : Numbering α β) :=
  (t.auths.keys.map fun a => t.effects.index (t.effect a)).toArray

def Numbering.grant (t : Numbering α β) : α ⊕ β → UInt64 × UInt64
  | .inl a => (GRANT_EXACT, t.auths.index a)
  | .inr e => (GRANT_ANY_ARGUMENTS, t.effects.index e)

theorem interned_effect (t : Numbering α β) (a : α) (known : a ∈ t.auths.keys) :
    t.authEffects[(t.auths.index a).toNat]? = some (t.effects.index (t.effect a)) ∧
      t.effects.keys[(t.effects.index (t.effect a)).toNat]? = some (t.effect a) := by
  exact ⟨by simp [Numbering.authEffects, (search_hit t.auths a known).2],
    (search_hit t.effects _ ((t.exactEffects _).mpr ⟨a, known, rfl⟩)).2⟩

theorem interned_grants (t : Numbering α β) (a : α) (known : a ∈ t.auths.keys)
    (grants : List (α ⊕ β)) :
    matchesAuthority (grants.map t.grant).toArray (t.auths.index a) (t.effects.index (t.effect a)) ↔
      .inl a ∈ grants ∨ .inr (t.effect a) ∈ grants := by
  have effect := (t.exactEffects (t.effect a)).mpr ⟨a, known, rfl⟩
  simp only [matchesAuthority, List.mem_toArray, List.mem_map]
  constructor
  · rintro (⟨g, mem, eq⟩ | ⟨g, mem, eq⟩)
    · cases g with
      | inl k =>
        have same := (search_exact t.auths a known k).mp (congrArg Prod.snd eq)
        exact .inl (same ▸ mem)
      | inr _ => exact False.elim ((by decide : GRANT_ANY_ARGUMENTS ≠ exactGrant) (congrArg Prod.fst eq))
    · cases g with
      | inr k =>
        have same := (search_exact t.effects _ effect k).mp (congrArg Prod.snd eq)
        exact .inr (same ▸ mem)
      | inl _ => exact False.elim ((by decide : GRANT_EXACT ≠ anyArguments) (congrArg Prod.fst eq))
  · rintro (exactKey | anyArgs)
    · exact .inl ⟨.inl a, exactKey, rfl⟩
    · exact .inr ⟨.inr (t.effect a), anyArgs, rfl⟩

structure HostRule (α : Type) where
  id : DefinitionId
  direct : List α

structure HostNode (α : Type) extends HostRule α where
  edges : List GraphEdge

def HostRule.number (t : Dictionary α) (r : HostRule α) : RuleRow :=
  ⟨r.id, r.direct.map t.index⟩

def HostNode.number (t : Dictionary α) (n : HostNode α) : NodeRow :=
  ⟨n.toHostRule.number t, n.edges⟩

-- Host traversal uses the same package, item and unresolved note numbers.
-- Its direct requirements have not yet been converted to indices.
structure HostGraph (α : Type) where
  auths : Dictionary α
  nodes : List (HostNode α)
  rules : List (HostRule α)
  contents : ∀ a, a ∈ auths.keys ↔
    (∃ n ∈ nodes, a ∈ n.direct) ∨ (∃ r ∈ rules, a ∈ r.direct)

def HostGraph.packedNodes (h : HostGraph α) := h.nodes.map (HostNode.number h.auths)
def HostGraph.packedRules (h : HostGraph α) := h.rules.map (HostRule.number h.auths)

def HostGraph.step (h : HostGraph α) : GraphStep :=
  fun src dst => ∃ n, Selected h.nodes (·.id) src n ∧ dst ∈ n.edges.filterMap graphTarget

def HostGraph.validEdge (h : HostGraph α) : GraphEdge → Prop
  | .call _ => True
  | .handler eff _ => ∃ r, Selected h.rules HostRule.id eff r
  | .unresolved _ => False

def HostGraph.valid (h : HostGraph α) (src : DefinitionId) :=
  ∃ n, Selected h.nodes (·.id) src n ∧ ∀ e ∈ n.edges, h.validEdge e

def HostGraph.complete (h : HostGraph α) (root : DefinitionId) :=
  ∀ src, ReachableId h.step root src → h.valid src

def HostGraph.direct (h : HostGraph α) (src : DefinitionId) (a : α) :=
  ∃ n, Selected h.nodes (·.id) src n ∧ (a ∈ n.direct ∨
    ∃ eff target rule, GraphEdge.handler eff target ∈ n.edges ∧
      Selected h.rules HostRule.id eff rule ∧ a ∈ rule.direct)

def HostGraph.needs (h : HostGraph α) (root : DefinitionId) (seeds : List α) (a : α) :=
  a ∈ seeds ∨ ∃ src, ReachableId h.step root src ∧ h.direct src a

theorem selected_map {xs : List α} {key : DefinitionId} {y : β}
    (f : α → β) (id : β → DefinitionId) :
    Selected (xs.map f) id key y ↔ ∃ x, Selected xs (id ∘ f) key x ∧ f x = y := by
  constructor
  · rintro ⟨i, lt, eq, same, first⟩
    have pos : i < xs.length := by simpa using lt
    rw [List.getElem_map] at eq
    subst y
    refine ⟨xs[i], ⟨i, pos, rfl, same, ?_⟩, rfl⟩
    intro j early
    simpa using first j early
  · rintro ⟨x, ⟨i, lt, rfl, same, first⟩, rfl⟩
    refine ⟨i, by simpa, List.getElem_map f, same, ?_⟩
    intro j early
    simpa using first j early

theorem packed_step (h : HostGraph α) :
    follows h.packedNodes = h.step := by
  funext src dst
  apply propext
  simp only [follows, HostGraph.packedNodes, PickNode, selected_map, HostGraph.step]
  constructor
  · rintro ⟨_, ⟨n, chosen, rfl⟩, edge⟩
    exact ⟨n, chosen, edge⟩
  · rintro ⟨n, chosen, edge⟩
    exact ⟨_, ⟨n, chosen, rfl⟩, edge⟩

theorem packed_valid (h : HostGraph α) (src : DefinitionId) :
    nodeValid h.packedNodes h.packedRules src ↔ h.valid src := by
  have same : ∀ e, edgeValid h.packedRules e ↔ h.validEdge e := by
    intro e
    cases e with
    | handler eff target =>
      simp only [edgeValid, HostGraph.validEdge, PickRule, HostGraph.packedRules, selected_map]
      constructor
      · rintro ⟨_, r, picked, _⟩
        exact ⟨r, picked⟩
      · rintro ⟨r, picked⟩
        exact ⟨_, r, picked, rfl⟩
    | _ => rfl
  simp only [nodeValid, HostGraph.packedNodes, PickNode, selected_map, same]
  constructor
  · rintro ⟨_, ⟨n, chosen, rfl⟩, good⟩
    exact ⟨n, chosen, good⟩
  · rintro ⟨n, chosen, good⟩
    exact ⟨_, ⟨n, chosen, rfl⟩, good⟩

theorem host_direct (h : HostGraph α) (n : HostNode α) (member : n ∈ h.nodes) :
    n.direct ⊆ h.auths.keys :=
  fun a seen => (h.contents a).mpr (.inl ⟨n, member, seen⟩)

theorem host_rule (h : HostGraph α) (r : HostRule α) (member : r ∈ h.rules) :
    r.direct ⊆ h.auths.keys :=
  fun a seen => (h.contents a).mpr (.inr ⟨r, member, seen⟩)

theorem packed_direct (h : HostGraph α) (src : DefinitionId) (id : UInt64) :
    nodeNeeds h.packedNodes h.packedRules src id ↔
      ∃ a, h.direct src a ∧ h.auths.keys[id.toNat]? = some a := by
  simp only [nodeNeeds, HostGraph.packedNodes, PickNode, selected_map, edgeNeeds, PickRule,
    HostGraph.packedRules]
  constructor
  · rintro ⟨_, ⟨n, chosen, rfl⟩, direct | ⟨eff, target, _, edge, ⟨r, picked, rfl⟩, rule⟩⟩
    · have present := host_direct h n (selected_member chosen).1
      obtain ⟨a, member, read⟩ := (interned_keys h.auths n.direct present id).mp direct
      exact ⟨a, ⟨n, chosen, .inl member⟩, read⟩
    · have present := host_rule h r (selected_member picked).1
      obtain ⟨a, member, read⟩ := (interned_keys h.auths r.direct present id).mp rule
      exact ⟨a, ⟨n, chosen, .inr ⟨eff, target, r, edge, picked, member⟩⟩, read⟩
  · rintro ⟨a, ⟨n, chosen, direct | ⟨eff, target, r, edge, picked, member⟩⟩, read⟩
    · exact ⟨_, ⟨n, chosen, rfl⟩, .inl (List.mem_map.mpr ⟨a, direct, search_position h.auths read⟩)⟩
    · exact ⟨_, ⟨n, chosen, rfl⟩, .inr ⟨eff, target, _, edge, ⟨r, picked, rfl⟩,
        List.mem_map.mpr ⟨a, member, search_position h.auths read⟩⟩⟩

structure HostLimits (h : HostGraph α) where
  fits : (packGraph h.packedNodes h.packedRules).size < 2^64
  nodes : h.nodes.length ≤ GATE_NONE.toNat
  rules : h.rules.length ≤ GATE_NONE.toNat
  direct : ∀ n ∈ h.nodes, h.auths.keys.length + n.direct.length < 2^64
  handler : ∀ r ∈ h.rules, h.auths.keys.length + r.direct.length < 2^64

def HostGraph.layout (h : HostGraph α) (limits : HostLimits h) : GraphLayout where
  nodes := h.packedNodes
  rules := h.packedRules
  fits := limits.fits
  nodeRoom := by simpa [HostGraph.packedNodes] using limits.nodes
  ruleRoom := by simpa [HostGraph.packedRules] using limits.rules
  auths := h.auths.keys.map h.auths.index
  direct := by
    intro n member
    obtain ⟨node, mem, rfl⟩ := List.mem_map.mp member
    exact List.map_subset _ (host_direct h node mem)
  handler := by
    intro r member
    obtain ⟨rule, mem, rfl⟩ := List.mem_map.mp member
    exact List.map_subset _ (host_rule h rule mem)
  directRoom := by
    intro n member
    obtain ⟨node, mem, rfl⟩ := List.mem_map.mp member
    simpa [HostNode.number, HostRule.number] using limits.direct node mem
  handlerRoom := by
    intro r member
    obtain ⟨rule, mem, rfl⟩ := List.mem_map.mp member
    simpa [HostRule.number] using limits.handler rule mem

theorem packed_complete (h : HostGraph α) (limits : HostLimits h) (root : DefinitionId) :
    Complete (h.layout limits) root ↔ h.complete root := by
  simp only [Complete, HostGraph.layout, packed_step, packed_valid, HostGraph.complete]

theorem packed_needs (h : HostGraph α) (limits : HostLimits h)
    (root : DefinitionId) (seeds : List α) (known : seeds ⊆ h.auths.keys) (id : UInt64) :
    Required (h.layout limits) root (seeds.map h.auths.index) id ↔
      ∃ a, h.needs root seeds a ∧ h.auths.keys[id.toNat]? = some a := by
  simp only [Required, HostGraph.layout, packed_step, packed_direct, interned_keys h.auths seeds known]
  constructor
  · rintro (⟨a, seen, read⟩ | ⟨src, reachable, a, need, read⟩)
    · exact ⟨a, .inl seen, read⟩
    · exact ⟨a, .inr ⟨src, reachable, need⟩, read⟩
  · rintro ⟨a, seen | ⟨src, reachable, need⟩, read⟩
    · exact .inl ⟨a, seen, read⟩
    · exact .inr ⟨src, reachable, a, need, read⟩

-- The Rust host converts both coordinates back to u32 in def(). Keep
-- that conversion observable even for arbitrary packed definitions.
abbrev HostPosition := UInt32 × UInt32
abbrev DecodedRecords (α : Type) := List (α × List HostPosition)

def hostDef (d : DefinitionId) : HostPosition := (d.pkg.toUInt32, d.item.toUInt32)

def readSteps (out : Words) : Nat → Nat → Option (List HostPosition × Nat)
  | 0, p => some ([], p)
  | n + 1, p => do
    let pkg ← out[p]?
    let item ← out[p + 1]?
    let (tail, next) ← readSteps out n (p + PATH_STEP_WORDS)
    pure ((pkg.toUInt32, item.toUInt32) :: tail, next)

def readTrail (out : Words) (p : Nat) : Option (List HostPosition × Nat) := do
  let count ← out[p]?
  readSteps out count.toNat (p + 1)

def readRows (keys : List α) (out : Words) : Nat → Nat → Option (DecodedRecords α × Nat)
  | 0, p => some ([], p)
  | n + 1, p => do
    let id ← out[p]?
    let (path, afterPath) ← readTrail out (p + 1)
    let key ← keys[id.toNat]?
    let (tail, next) ← readRows keys out n afterPath
    pure ((key, path) :: tail, next)

def readSuccess (keys : List α) (out : Words) : Option (DecodedRecords α × Nat) := do
  let tag ← out[REQ_CODE]?
  guard (tag = REQ_OK)
  let n ← out[REQ_COUNT]?
  readRows keys out n.toNat REQ_RECORDS

theorem decode_steps {out : Words} {p : Nat} (trail : List DefinitionId)
    (part : Segment out p (stepWords trail)) :
    readSteps out trail.length p = some (trail.map hostDef, p + (stepWords trail).length) := by
  induction trail generalizing p with
  | nil => simp [readSteps, stepWords]
  | cons d rest ih =>
    have split : Segment out p ([d.pkg, d.item] ++ stepWords rest) := part
    obtain ⟨front, tail⟩ := segment_split split
    have pkg := segment_read front (j := 0) (w := d.pkg) (by simp)
    have item := segment_read front (j := 1) (w := d.item) (by simp)
    have next : p + PATH_STEP_WORDS + (stepWords rest).length =
        p + (stepWords (d :: rest)).length := by
      rw [step_count, step_count, List.length_cons, Nat.succ_mul]
      omega
    simp only [List.length_cons, readSteps, Nat.add_zero] at pkg ⊢
    rw [pkg, item, ← next]
    simp [ih (p := p + PATH_STEP_WORDS) tail, hostDef]

theorem decode_trail {out : Words} {p : Nat} (trail : List DefinitionId)
    (part : Segment out p (pathReport trail)) :
    readTrail out p = some (trail.map hostDef, p + (pathReport trail).length) := by
  have split : Segment out p ([trail.length.toUInt64] ++ stepWords trail) := part
  obtain ⟨front, tail⟩ := segment_split split
  have count := segment_read front (j := 0) (w := trail.length.toUInt64) (by simp)
  have fits : trail.length < 2^64 := by
    have bound := segment_bound tail
    rw [step_count] at bound
    unfold PATH_STEP_WORDS at bound
    omega
  have cast : trail.length.toUInt64.toNat = trail.length := Nat.mod_eq_of_lt fits
  have next : p + (pathReport trail).length = p + 1 + (stepWords trail).length := by
    simp only [pathReport, List.length_cons]
    omega
  rw [next, readTrail]
  simp only [Nat.add_zero] at count
  simp [count, cast, decode_steps (p := p + 1) trail tail]

inductive Decoded (keys : List α) : List AuthorityWitness → DecodedRecords α → Prop where
  | nil : Decoded keys [] []
  | cons {w : AuthorityWitness} {row : α × List HostPosition} {rest rows} :
      (keys[w.auth.toNat]? = some row.1 ∧ row.2 = w.trail.map hostDef) →
      Decoded keys rest rows → Decoded keys (w :: rest) (row :: rows)

theorem decode_rows {out : Words} {p : Nat} (keys : List α) (entries : List AuthorityWitness)
    (part : Segment out p (entries.flatMap witnessReport))
    (known : ∀ id ∈ subjectKeys entries, ∃ a, keys[id.toNat]? = some a) :
    ∃ rows, readRows keys out entries.length p =
      some (rows, p + (entries.flatMap witnessReport).length) ∧ Decoded keys entries rows := by
  induction entries generalizing p with
  | nil => exact ⟨[], rfl, .nil⟩
  | cons w rest ih =>
    rw [List.flatMap_cons] at part
    obtain ⟨first, tail⟩ := segment_split part
    have split : Segment out p ([w.auth] ++ pathReport w.trail) := first
    obtain ⟨id, path⟩ := segment_split split
    have read := segment_read id (j := 0) (w := w.auth) (by simp)
    obtain ⟨key, atKey⟩ := known w.auth (by simp [subjectKeys])
    have pos : p + (witnessReport w).length = p + 1 + (pathReport w.trail).length := by
      simp only [witnessReport, List.length_cons]
      omega
    rw [pos] at tail
    obtain ⟨rows, run, decoded⟩ := ih tail (fun id h => known id (List.mem_cons_of_mem _ h))
    refine ⟨(key, w.trail.map hostDef) :: rows, ?_, .cons ⟨atKey, rfl⟩ decoded⟩
    simp only [Nat.add_zero] at read
    rw [List.length_cons, readRows, List.flatMap_cons, List.length_append, ← Nat.add_assoc, pos]
    simp [read, decode_trail (p := p + 1) w.trail path, atKey, run]

theorem decode_success (keys : List α) (entries : List AuthorityWitness)
    (fits : (successReport entries).size < 2^64)
    (known : ∀ id ∈ subjectKeys entries, ∃ a, keys[id.toNat]? = some a) :
    ∃ rows, readSuccess keys (successReport entries) =
      some (rows, (successReport entries).size) ∧ Decoded keys entries rows := by
  have bound := fits
  simp only [successReport, List.size_toArray, List.length_cons] at bound
  have count : entries.length.toUInt64.toNat = entries.length :=
    Nat.mod_eq_of_lt (show entries.length < 2^64 by have := report_size entries; omega)
  have part : Segment (successReport entries) REQ_RECORDS (entries.flatMap witnessReport) :=
    ⟨fits, ⟨[REQ_OK, entries.length.toUInt64], [], by simp [successReport], rfl⟩⟩
  obtain ⟨rows, run, decoded⟩ := decode_rows keys entries part known
  have tag : (successReport entries)[REQ_CODE]? = some REQ_OK := by simp [successReport, REQ_CODE]
  have size : (successReport entries)[REQ_COUNT]? = some entries.length.toUInt64 := by
    simp [successReport, REQ_COUNT]
  have len : (successReport entries).size = REQ_RECORDS + (entries.flatMap witnessReport).length := by
    simp only [successReport, List.size_toArray, List.length_cons, REQ_RECORDS]
    omega
  exact ⟨rows, by simp [readSuccess, guard, tag, size, count, run, len], decoded⟩

theorem decoded_numbering {t : Dictionary α} {entries : List AuthorityWitness} {rows : DecodedRecords α}
    (decoded : Decoded t.keys entries rows) :
    subjectKeys entries = (rows.map Prod.fst).map t.index ∧ rows.map Prod.fst ⊆ t.keys := by
  induction decoded with
  | nil => exact ⟨rfl, by simp⟩
  | @cons w row rest rows h tail ih =>
    obtain ⟨eq, known⟩ := ih
    constructor
    · change w.auth :: subjectKeys rest = t.index row.1 :: (rows.map Prod.fst).map t.index
      rw [eq, search_position t h.1]
    · intro a member
      rcases List.mem_cons.mp member with rfl | later
      · exact List.mem_iff_getElem?.mpr ⟨_, h.1⟩
      · exact known later

theorem host_known (h : HostGraph α) (root : DefinitionId) (seeds : List α)
    (known : seeds ⊆ h.auths.keys) {a : α} (need : h.needs root seeds a) :
    a ∈ h.auths.keys := by
  rcases need with seed | ⟨_, _, n, chosen, direct | ⟨_, _, r, _, picked, rule⟩⟩
  · exact known seed
  · exact host_direct h n (selected_member chosen).1 direct
  · exact host_rule h r (selected_member picked).1 rule

theorem decoded_exact (h : HostGraph α) (limits : HostLimits h) (root : DefinitionId)
    (seeds : List α) (known : seeds ⊆ h.auths.keys)
    {entries : List AuthorityWitness} {rows : DecodedRecords α}
    (decoded : Decoded h.auths.keys entries rows) (unique : (subjectKeys entries).Nodup)
    (coverage : ∀ id, id ∈ subjectKeys entries ↔ Required (h.layout limits) root
      (seeds.map h.auths.index) id) :
    (rows.map Prod.fst).Nodup ∧ ∀ a, a ∈ rows.map Prod.fst ↔ h.needs root seeds a := by
  obtain ⟨numbers, present⟩ := decoded_numbering (t := h.auths) decoded
  rw [numbers] at unique
  refine ⟨unique.of_map _ (fun _ _ ne eq => ne (congrArg h.auths.index eq)), ?_⟩
  intro a
  have both := coverage (h.auths.index a)
  rw [numbers, interned_keys _ _ present, packed_needs h limits root seeds known] at both
  constructor
  · intro seen
    have read := (search_hit h.auths a (present seen)).2
    obtain ⟨_, required, eq⟩ := both.mp ⟨a, seen, read⟩
    rw [read] at eq
    cases eq
    exact required
  · intro need
    have read := (search_hit h.auths a (host_known h root seeds known need)).2
    obtain ⟨_, seen, eq⟩ := both.mpr ⟨a, need, read⟩
    rw [read] at eq
    cases eq
    exact seen

def HostAnswer (h : HostGraph α) (ok : Prop) (needs : α → Prop) (out : Words) : Prop :=
  (sq out REQ_CODE.toUInt64 = REQ_OK ↔ ok) ∧
  (ok → ∃ entries rows, out = successReport entries ∧
    readSuccess h.auths.keys out = some (rows, out.size) ∧ Decoded h.auths.keys entries rows ∧
    (rows.map Prod.fst).Nodup ∧ ∀ a, a ∈ rows.map Prod.fst ↔ needs a)

theorem host_success (h : HostGraph α) (limits : HostLimits h) (root : DefinitionId)
    (seeds : List α) (known : seeds ⊆ h.auths.keys) (out : Words)
    (outcome : LookupOutcome (h.layout limits) (Complete (h.layout limits) root)
      (Required (h.layout limits) root (seeds.map h.auths.index)) out) :
    HostAnswer h (h.complete root) (h.needs root seeds) out := by
  obtain ⟨ok, _, success⟩ := outcome
  rw [packed_complete] at ok success
  refine ⟨ok, ?_⟩
  intro valid
  obtain ⟨entries, rfl, fits, _, _, unique, coverage⟩ := success valid
  have present : ∀ id ∈ subjectKeys entries, ∃ a, h.auths.keys[id.toNat]? = some a := by
    intro id seen
    obtain ⟨a, _, read⟩ := (packed_needs h limits root seeds known id).mp ((coverage id).mp seen)
    exact ⟨a, read⟩
  obtain ⟨rows, run, decoded⟩ := decode_success h.auths.keys entries fits present
  exact ⟨entries, rows, rfl, run, decoded, decoded_exact h limits root seeds known decoded unique coverage⟩

theorem host_use (h : HostGraph α) (limits : HostLimits h) (root : DefinitionId)
    (space : SearchSpace (h.layout limits) root) (n : Nat) (enough : space.keys.length < n)
    (z : WalkStops) (idx : IndexStops) :
    let g := (h.layout limits).words
    let out := graphRequirements z idx n g AUTH_OP_USE root.pkg root.item 0 0
    Sufficient (fun f => «requirements$fuel» f g AUTH_OP_USE root.pkg root.item 0 0) out ∧
      HostAnswer h (h.complete root) (h.needs root []) out := by
  obtain ⟨ready, outcome⟩ := emitted_graph z idx (.use root 0 0 space enough)
  exact ⟨ready, host_success h limits root [] (by simp) _ outcome⟩

def HasHandler (h : HostGraph α) (effect root : DefinitionId) : Prop :=
  (∃ r, Selected h.rules HostRule.id effect r) ∧ h.complete root

def HandlerNeeds (h : HostGraph α) (effect root : DefinitionId) (a : α) : Prop :=
  ∃ r, Selected h.rules HostRule.id effect r ∧ h.needs root r.direct a

theorem host_handler (h : HostGraph α) (limits : HostLimits h) (effect root : DefinitionId)
    (space : SearchSpace (h.layout limits) root) (n : Nat) (enough : space.keys.length < n)
    (z : WalkStops) (idx : IndexStops) :
    let g := (h.layout limits).words
    let out := graphRequirements z idx n g AUTH_OP_HANDLER effect.pkg effect.item root.pkg root.item
    Sufficient (fun f => «requirements$fuel» f g AUTH_OP_HANDLER effect.pkg effect.item root.pkg root.item) out ∧
      HostAnswer h (HasHandler h effect root) (HandlerNeeds h effect root) out := by
  rcases select_row h.rules HostRule.id effect with missing | ⟨rule, chosen⟩
  · have absent : effect ∉ (h.layout limits).rules.map RuleRow.id := by
      simpa [HostGraph.layout, HostGraph.packedRules, Function.comp_def, HostRule.number] using missing
    have bad : ¬ HasHandler h effect root := by
      rintro ⟨⟨_, picked⟩, _⟩
      exact missing (selected_member picked).2
    obtain ⟨ready, ok, _⟩ := emitted_graph (rounds := n) z idx (.missing effect root absent)
    exact ⟨ready, ok.trans (iff_of_false id bad), fun valid => False.elim (bad valid)⟩
  have picked : PickRule (h.layout limits).rules effect (rule.number h.auths) :=
    (selected_map (HostRule.number h.auths) _).mpr ⟨rule, chosen, rfl⟩
  have known := host_rule h rule (selected_member chosen).1
  obtain ⟨ready, outcome⟩ := emitted_graph z idx (.handler effect root _ picked space enough)
  have valid : HasHandler h effect root = h.complete root :=
    propext ⟨And.right, fun ok => ⟨⟨rule, chosen⟩, ok⟩⟩
  have needs : HandlerNeeds h effect root = h.needs root rule.direct := by
    funext a
    exact propext (selected_iff chosen (fun r => h.needs root r.direct a))
  rw [valid, needs]
  exact ⟨ready, host_success h limits root rule.direct known _ outcome⟩

end Vesper.ForgeCorrespondence

namespace Vesper.ForgeCorrespondence
open TableEquations
open ForgeHost

-- Each push_runs call reserves one offset slot per row. The first
-- payload follows that directory and each later one follows the
-- variable-sized payload immediately before it.
def runAddresses (pack : α → List UInt64) : Nat → List α → List UInt64
  | _, [] => []
  | p, row :: rest => p.toUInt64 :: runAddresses pack (p + (pack row).length) rest

def runTable (pack : α → List UInt64) (base : Nat) (rows : List α) :=
  runAddresses pack (base + rows.length) rows ++ rows.flatMap pack

theorem run_count (pack : α → List UInt64) (rows : List α) (p : Nat) :
    (runAddresses pack p rows).length = rows.length := by
  induction rows generalizing p with
  | nil => rfl
  | cons row rest ih => simp [runAddresses, ih]

theorem run_position {x : Words} (pack : α → List UInt64) (rows : List α) (p : Nat)
    (part : Segment x p (rows.flatMap pack)) {i : Nat} {row : α}
    (member : rows[i]? = some row) :
    ∃ start, (runAddresses pack p rows)[i]? = some start ∧
      Segment x start.toNat (pack row) := by
  induction rows generalizing p i with
  | nil => simp at member
  | cons first rest ih =>
    rw [List.flatMap_cons] at part
    obtain ⟨front, tail⟩ := segment_split part
    cases i with
    | zero =>
      simp at member
      subst first
      have limit := segment_bound front
      have cast : p.toUInt64.toNat = p := Nat.mod_eq_of_lt (show p < 2^64 by omega)
      exact ⟨p.toUInt64, rfl, by rw [cast]; exact front⟩
    | succ i =>
      exact ih _ tail (by simpa using member : rest[i]? = some row)

theorem run_table {x : Words} (pack : α → List UInt64) (rows : List α) (base : Nat)
    (part : Segment x base (runTable pack base rows)) :
    let addresses := runAddresses pack (base + rows.length) rows
    Segment x base addresses ∧
      ∀ i row, rows[i]? = some row → ∃ start, addresses[i]? = some start ∧
        x[base + i]? = some start ∧ Segment x start.toNat (pack row) := by
  obtain ⟨directory, payload⟩ := segment_split part
  rw [run_count] at payload
  refine ⟨directory, ?_⟩
  intro i row member
  obtain ⟨start, offset, content⟩ := run_position pack rows _ payload member
  exact ⟨start, offset, segment_read directory offset, content⟩

theorem segment_end {x : Words} {p : Nat} {words : List UInt64}
    (part : Segment x p words) : p + words.length ≤ x.size := by
  obtain ⟨pre, post, layout, length⟩ := part.read
  have n := congrArg List.length layout
  simp only [Array.length_toList, List.length_append] at n
  omega

structure OperationPayload where
  kind : UInt64
  a : UInt64
  i : UInt64
  c : UInt64
  d : UInt64
  origins : List UInt64

def OperationPayload.pack (op : OperationPayload) :=
  op.kind :: op.a :: op.i :: op.c :: op.d :: op.origins.length.toUInt64 :: op.origins

def ExpansionRow.pack (row : ExpansionRow) := [row.policy, row.ceiling, row.parent]

def packGrants (entries : Grants) :=
  entries.size.toUInt64 :: entries.toList.flatMap (fun pair => [pair.1, pair.2])

structure GateRows where
  effects : List UInt64
  policies : List Grants
  ceilings : List Grants
  expansions : List ExpansionRow
  ops : List OperationPayload

abbrev gateHeaderSize := GATE_OP_BASE + 1

def GateRows.policyBase (r : GateRows) := gateHeaderSize + r.effects.length
def GateRows.policyWords (r : GateRows) := runTable packGrants r.policyBase r.policies
def GateRows.ceilingBase (r : GateRows) := r.policyBase + r.policyWords.length
def GateRows.ceilingWords (r : GateRows) := runTable packGrants r.ceilingBase r.ceilings
def GateRows.expansionBase (r : GateRows) := r.ceilingBase + r.ceilingWords.length
def GateRows.expansionWords (r : GateRows) := r.expansions.flatMap ExpansionRow.pack
def GateRows.operationBase (r : GateRows) := r.expansionBase + r.expansionWords.length
def GateRows.operationWords (r : GateRows) := runTable OperationPayload.pack r.operationBase r.ops
def GateRows.addresses (r : GateRows) :=
  runAddresses OperationPayload.pack (r.operationBase + r.ops.length) r.ops

def GateRows.header (r : GateRows) : List UInt64 :=
  [r.effects.length.toUInt64, gateHeaderSize.toUInt64,
   r.policies.length.toUInt64, r.policyBase.toUInt64,
   r.ceilings.length.toUInt64, r.ceilingBase.toUInt64,
   r.expansions.length.toUInt64, r.expansionBase.toUInt64,
   r.ops.length.toUInt64, r.operationBase.toUInt64]

def GateRows.words (r : GateRows) :=
  (r.header ++ (r.effects ++ (r.policyWords ++ (r.ceilingWords ++
    (r.expansionWords ++ r.operationWords))))).toArray

structure GateSegments (r : GateRows) : Prop where
  header : Segment r.words 0 r.header
  effects : Segment r.words gateHeaderSize r.effects
  policies : Segment r.words r.policyBase r.policyWords
  ceilings : Segment r.words r.ceilingBase r.ceilingWords
  expansions : Segment r.words r.expansionBase r.expansionWords
  operations : Segment r.words r.operationBase r.operationWords

theorem gate_segments (r : GateRows) (fits : r.words.size < 2^64) : GateSegments r := by
  have part : Segment r.words 0 (r.header ++ (r.effects ++ (r.policyWords ++ (r.ceilingWords ++
      (r.expansionWords ++ r.operationWords))))) :=
    ⟨fits, [], [], by simp [GateRows.words], rfl⟩
  obtain ⟨header, tail⟩ := segment_split part
  rw [Nat.zero_add, show r.header.length = gateHeaderSize from rfl] at tail
  obtain ⟨effects, tail⟩ := segment_split tail
  obtain ⟨policies, tail⟩ := segment_split tail
  obtain ⟨ceilings, tail⟩ := segment_split tail
  obtain ⟨expansions, ops⟩ := segment_split tail
  exact ⟨header, effects, policies, ceilings, expansions, ops⟩

theorem gate_field {r : GateRows} (parts : GateSegments r) (field : Nat) (value : UInt64)
    (read : r.header[field]? = some value) : r.words[field]? = some value := by
  simpa using segment_read parts.header read

theorem packed_operations {r : GateRows} (parts : GateSegments r) :
    OperationTable r.words r.addresses ∧
      ∀ p ∈ r.addresses, ∃ op ∈ r.ops, Segment r.words p.toNat op.pack := by
  obtain ⟨dir, get⟩ := run_table OperationPayload.pack r.ops r.operationBase parts.operations
  have size := segment_bound dir
  rw [run_count] at size
  have base : wd r.words GATE_OP_BASE.toUInt64 = r.operationBase.toUInt64 :=
    word_present (gate_field parts _ _ rfl)
  have count : wd r.words GATE_OPS.toUInt64 = r.ops.length.toUInt64 :=
    word_present (gate_field parts _ _ rfl)
  have addr : r.operationBase.toUInt64.toNat = r.operationBase :=
    Nat.mod_eq_of_lt (show r.operationBase < 2^64 by omega)
  have len : r.ops.length.toUInt64.toNat = r.ops.length :=
    Nat.mod_eq_of_lt (show r.ops.length < 2^64 by omega)
  refine ⟨⟨?_, ?_⟩, ?_⟩
  · rw [count, len, GateRows.addresses, run_count]
  · intro i p member
    rw [base, addr]
    exact segment_read dir member
  · intro p member
    obtain ⟨i, atId⟩ := List.mem_iff_getElem?.mp member
    have pos := (List.getElem?_eq_some_iff.mp atId).choose
    rw [GateRows.addresses, run_count] at pos
    obtain ⟨start, offset, _, content⟩ := get i _ (List.getElem?_eq_getElem pos)
    rw [GateRows.addresses, offset] at atId
    cases atId
    exact ⟨_, List.getElem_mem pos, content⟩

theorem fixed_rows {x : Words} {base width : Nat} (pack : α → List UInt64)
    (size : ∀ row, (pack row).length = width) (rows : List α)
    (part : Segment x base (rows.flatMap pack)) :
    base + rows.length * width ≤ x.size ∧
      ∀ i row, rows[i]? = some row → Segment x (base + i * width) (pack row) := by
  induction rows generalizing base with
  | nil =>
    simp only [List.flatMap_nil] at part
    exact ⟨by simpa using segment_end part, by simp⟩
  | cons row rest ih =>
    rw [List.flatMap_cons] at part
    obtain ⟨front, tail⟩ := segment_split part
    rw [size] at tail
    obtain ⟨bound, read⟩ := ih tail
    constructor
    · rw [List.length_cons, Nat.succ_mul]
      omega
    · intro i value member
      cases i with
      | zero =>
        simp at member
        simpa [← member] using front
      | succ i =>
        rw [Nat.succ_mul, show base + (i * width + width) = base + width + i * width by omega]
        exact read i value (by simpa using member)

theorem packed_expansions {r : GateRows} (parts : GateSegments r) :
    ExpansionTable r.words r.expansions.toArray := by
  have count : r.words[chainCount.toNat]? = some r.expansions.toArray.size.toUInt64 := by
    rw [List.size_toArray]
    exact gate_field parts _ _ rfl
  have base : r.words[chainBase.toNat]? = some r.expansionBase.toUInt64 := gate_field parts _ _ rfl
  have bound := segment_bound parts.expansions
  have addr : r.expansionBase.toUInt64.toNat = r.expansionBase :=
    Nat.mod_eq_of_lt (show r.expansionBase < 2^64 by omega)
  obtain ⟨limit, get⟩ := fixed_rows (width := rowWidth) ExpansionRow.pack (fun _ => rfl)
    r.expansions parts.expansions
  refine ⟨Nat.le_of_lt parts.header.fits, count, _, base, by rw [addr, List.size_toArray]; exact limit, ?_⟩
  intro i row member field
  rw [List.getElem?_toArray] at member
  rw [addr]
  apply segment_read (get i row member)
  cases field <;> rfl

theorem grant_encoding {r : GateRows} (parts : GateSegments r)
    {a effect : UInt64} (atEffect : r.effects[a.toNat]? = some effect)
    {p : UInt64} {entries : Grants} (part : Segment r.words p.toNat (packGrants entries)) :
    GrantEncoding r.words p a effect entries := by
  let pair := fun g : UInt64 × UInt64 => [g.1, g.2]
  have split : Segment r.words p.toNat ([entries.size.toUInt64] ++ entries.toList.flatMap pair) := part
  obtain ⟨count, content⟩ := segment_split split
  have read := segment_read count (j := 0) (w := entries.size.toUInt64) rfl
  obtain ⟨limit, get⟩ := fixed_rows (width := grantWidth) pair (fun _ => rfl) entries.toList content
  rw [Array.length_toList] at limit
  refine ⟨Nat.le_of_lt part.fits, by simpa using read, limit, ?_, ?_⟩
  · exact ⟨gateHeaderSize.toUInt64, gate_field parts _ _ rfl, segment_read parts.effects atEffect⟩
  · intro i g member
    have row := get i g (by simpa using member)
    exact ⟨segment_read row (j := 0) rfl, segment_read row (j := 1) rfl⟩

def GateRows.grants (r : GateRows) : Directory → List Grants
  | .macroPolicy => r.policies
  | .callerCeiling => r.ceilings

def GateRows.directory (r : GateRows) : Directory → Nat
  | .macroPolicy => r.policyBase
  | .callerCeiling => r.ceilingBase

theorem packed_directory {r : GateRows} (parts : GateSegments r) (d : Directory) :
    r.words[d.header.toNat]? = some (r.directory d).toUInt64 ∧
      Segment r.words (r.directory d) (runTable packGrants (r.directory d) (r.grants d)) := by
  cases d with
  | macroPolicy => exact ⟨gate_field parts _ _ rfl, parts.policies⟩
  | callerCeiling => exact ⟨gate_field parts _ _ rfl, parts.ceilings⟩

theorem packed_location {r : GateRows} (parts : GateSegments r) (d : Directory)
    {a effect id : UInt64} {row : ExpansionRow} {entries : Grants}
    (atEffect : r.effects[a.toNat]? = some effect)
    (real : id ≠ absentRow) (atRow : r.expansions[id.toNat]? = some row)
    (found : d.field.read row ≠ absentRow)
    (atGrant : (r.grants d)[(d.field.read row).toNat]? = some entries) :
    Located r.words r.expansions.toArray id a effect d entries := by
  obtain ⟨header, part⟩ := packed_directory parts d
  have room := segment_bound part
  have cast : (r.directory d).toUInt64.toNat = r.directory d :=
    Nat.mod_eq_of_lt (show r.directory d < 2^64 by omega)
  obtain ⟨start, _, offset, content⟩ := (run_table _ _ _ part).2 _ _ atGrant
  exact ⟨row, _, start, real, by simpa, found, header, by rw [cast]; exact offset,
    grant_encoding parts atEffect content⟩

def GateRows.references (r : GateRows) (id : UInt64) (d : Directory) (entries : Grants) : Prop :=
  id ≠ absentRow ∧ ∃ row, r.expansions[id.toNat]? = some row ∧ d.field.read row ≠ absentRow ∧
    (r.grants d)[(d.field.read row).toNat]? = some entries

structure GateReferences (r : GateRows) (t : AuthorityTable) (id key : UInt64) : Prop where
  effect : r.effects[key.toNat]? = some (t.effect key)
  path : ParentPath r.expansions.toArray id (id :: t.parents id)
  room : (id :: t.parents id).length ≤ r.expansions.length
  emit : ∀ p ∈ id :: t.parents id, r.references p .macroPolicy (t.policies p)
  caller : r.references id .callerCeiling (t.ceiling id)

theorem packed_references {r : GateRows} (parts : GateSegments r)
    {t : AuthorityTable} {id key : UInt64} (refs : GateReferences r t id key) :
    Recorded t r.words r.expansions.toArray id key := by
  obtain ⟨real, row, atRow, found, atGrant⟩ := refs.caller
  refine ⟨refs.path, by simpa using refs.room, ?_,
    packed_location parts _ refs.effect real atRow found atGrant⟩
  intro p member
  obtain ⟨present, _, data, macroRef, policy⟩ := refs.emit p member
  exact packed_location parts _ refs.effect present data macroRef policy

theorem packed_operation {x : Words} {p : UInt64} {op : OperationPayload}
    (part : Segment x p.toNat op.pack) :
    wd x (p + opKind) = op.kind ∧ wd x (p + opA) = op.a ∧ wd x (p + opB) = op.i ∧
    wd x (p + opC) = op.c ∧ wd x (p + opD) = op.d ∧
    wd x (p + originCount) = op.origins.length.toUInt64 ∧ op.origins.length < 2^64 ∧
    Segment x (p.toNat + firstOrigin.toNat) op.origins := by
  have split : Segment x p.toNat ([op.kind, op.a, op.i, op.c, op.d, op.origins.length.toUInt64]
      ++ op.origins) := part
  have tail : Segment x (p.toNat + firstOrigin.toNat) op.origins := (segment_split split).2
  have bound := segment_bound tail
  exact ⟨read_offset part opKind rfl, read_offset part opA rfl, read_offset part opB rfl,
    read_offset part opC rfl, read_offset part opD rfl, read_offset part originCount rfl,
    by omega, tail⟩

def GateRequest (r : GateRows) (t : AuthorityTable) (l : GraphLayout) (n : Nat)
    (op : OperationPayload) : Prop :=
  op.origins ≠ [] → ∃ ok wanted, OperationSpec l n op.kind op.a op.i op.c op.d ok wanted ∧
    (ok → ∀ id ∈ op.origins, ∀ key, wanted key → GateReferences r t id key)

theorem packed_request {r : GateRows} (parts : GateSegments r)
    {t : AuthorityTable} {l : GraphLayout} {n : Nat} {op : OperationPayload} {p : UInt64}
    (part : Segment r.words p.toNat op.pack) (request : GateRequest r t l n op)
    (generated : wd r.words (p + originCount) ≠ 0) :
    ∃ ok wanted, RowSpec l n r.words p ok wanted ∧
      (ok → Nonempty (RowOrigins t r.words r.expansions.toArray p wanted)) := by
  obtain ⟨kind, a, i, c, d, count, bound, origins⟩ := packed_operation part
  rw [count] at generated
  obtain ⟨ok, wanted, spec, refs⟩ := request (by intro eq; rw [eq] at generated; exact generated rfl)
  refine ⟨ok, wanted, by rw [RowSpec, kind, a, i, c, d]; exact spec, ?_⟩
  intro valid
  exact ⟨⟨op.origins, by rw [count]; exact (Nat.mod_eq_of_lt bound).symm,
    fun _ _ member => segment_read origins member,
    fun id member key need => packed_references parts (refs valid id member key need)⟩⟩

theorem packed_gate (t : AuthorityTable) (r : GateRows) (fits : r.words.size < 2^64)
    (z : GateStops) (idx : IndexStops) (stops : WalkStops) (l : GraphLayout) (n : Nat)
    (inputs : ∀ op ∈ r.ops, GateRequest r t l n op) :
    let graph := searchCalls l stops n
    Sufficient (fun f => «fg_gate$fuel» f l.words r.words) (runGate z graph l.words r.words) ∧
    GateTrace t r.expansions.toArray graph l.words r.words r.addresses 0 initialScratch
      (stampRows r.expansions 0 #[]) (runGate z graph l.words r.words) := by
  have parts := gate_segments r fits
  obtain ⟨table, contents⟩ := packed_operations parts
  have gate := graph_gate (t := t) (packed_expansions parts) table z idx stops l n
  rw [List.toList_toArray] at gate
  apply gate
  intro p member generated
  obtain ⟨op, seen, part⟩ := contents p member
  exact packed_request parts part (inputs op seen) generated

-- Operation origins include source tokens. Their source location is
-- immaterial to the gate. Projection preserves the order and multiplicity
-- of expansion origins.
inductive HostKind where
  | use (root : DefinitionId)
  | handler (effect root : DefinitionId)
  | indirect

structure HostOperation (ε : Type) where
  kind : HostKind
  origins : List (Option ε)

structure HostExpansion (ε μ π : Type) where
  macroDef : μ
  caller : π
  parent : Option ε

structure HostGate (α β ε μ π : Type) where
  numbering : Numbering α β
  macros : Dictionary μ
  ceilings : Dictionary π
  ids : Dictionary ε
  macroGrants : μ → List (α ⊕ β)
  callerGrants : π → List (α ⊕ β)
  expansion : ε → HostExpansion ε μ π
  ancestors : ε → List ε
  operations : List (HostOperation ε)

variable {α β ε μ π : Type}

def HostOperation.generated (op : HostOperation ε) := op.origins.filterMap id

def HostOperation.payload (t : Dictionary ε) (op : HostOperation ε) : OperationPayload :=
  let origins := op.generated.map t.index
  match op.kind with
  | .use src => ⟨AUTH_OP_USE, src.pkg, src.item, 0, 0, origins⟩
  | .handler eff src => ⟨AUTH_OP_HANDLER, eff.pkg, eff.item, src.pkg, src.item, origins⟩
  | .indirect => ⟨AUTH_OP_INDIRECT, 0, 0, 0, 0, origins⟩

def HostGate.row (h : HostGate α β ε μ π) (id : ε) : ExpansionRow :=
  let r := h.expansion id
  ⟨h.macros.index r.macroDef, h.ceilings.index r.caller,
    (r.parent.map h.ids.index).getD GATE_NONE⟩

def HostGate.packPolicy (h : HostGate α β ε μ π) (m : μ) : Grants :=
  ((h.macroGrants m).map h.numbering.grant).toArray

def HostGate.packCaller (h : HostGate α β ε μ π) (p : π) : Grants :=
  ((h.callerGrants p).map h.numbering.grant).toArray

def HostGate.rows (h : HostGate α β ε μ π) : GateRows :=
  ⟨h.numbering.authEffects.toList, h.macros.keys.map h.packPolicy, h.ceilings.keys.map h.packCaller,
    h.ids.keys.map h.row, h.operations.map (HostOperation.payload h.ids)⟩

def HostGate.table (h : HostGate α β ε μ π) : AuthorityTable where
  effect key := h.numbering.authEffects[key.toNat]?.getD GATE_NONE
  policies id := (h.ids.keys[id.toNat]?.map (fun e => h.packPolicy (h.expansion e).macroDef)).getD #[]
  ceiling id := (h.ids.keys[id.toNat]?.map (fun e => h.packCaller (h.expansion e).caller)).getD #[]
  parents id := (h.ids.keys[id.toNat]?.map (fun e => (h.ancestors e).map h.ids.index)).getD []

inductive InvocationPath (h : HostGate α β ε μ π) : Option ε → List ε → Prop where
  | source : InvocationPath h none []
  | expansion {e : ε} {rest : List ε} :
      e ∈ h.ids.keys → InvocationPath h (h.expansion e).parent rest →
      InvocationPath h (some e) (e :: rest)

structure ValidOrigin (h : HostGate α β ε μ π) (e : ε) : Prop where
  path : InvocationPath h (some e) (e :: h.ancestors e)
  policies : ∀ p ∈ e :: h.ancestors e, (h.expansion p).macroDef ∈ h.macros.keys
  ceiling : (h.expansion e).caller ∈ h.ceilings.keys

theorem projected_origins (ids : Dictionary ε) (op : HostOperation ε) :
    (op.payload ids).origins = op.generated.map ids.index := by
  unfold HostOperation.payload
  split <;> rfl

theorem origin_read (h : HostGate α β ε μ π) {e : ε} (known : e ∈ h.ids.keys) :
    h.rows.expansions[(h.ids.index e).toNat]? = some (h.row e) ∧
    h.table.policies (h.ids.index e) = h.packPolicy (h.expansion e).macroDef ∧
    h.table.ceiling (h.ids.index e) = h.packCaller (h.expansion e).caller ∧
    h.table.parents (h.ids.index e) = (h.ancestors e).map h.ids.index := by
  simp [HostGate.rows, HostGate.table, (search_hit h.ids e known).2]

theorem invocation_members {h : HostGate α β ε μ π} {site : Option ε} {path : List ε}
    (links : InvocationPath h site path) : path ⊆ h.ids.keys := by
  induction links with
  | source => simp
  | expansion known _ ih => exact List.cons_subset.mpr ⟨known, ih⟩

theorem invocation_shrinks {h : HostGate α β ε μ π} {site : Option ε} {path : List ε}
    (links : InvocationPath h site path) (e : ε) (member : e ∈ path) :
    ∃ rest, InvocationPath h (some e) (e :: rest) ∧ rest.length < path.length := by
  induction links with
  | source => simp at member
  | @expansion head rest known tail ih =>
    rcases List.mem_cons.mp member with rfl | later
    · exact ⟨_, .expansion known tail, by simp⟩
    · obtain ⟨others, invocation, lt⟩ := ih later
      exact ⟨others, invocation, by simp; omega⟩

theorem invocation_unique {h : HostGate α β ε μ π} {site : Option ε} {path other : List ε}
    (links : InvocationPath h site path) (same : InvocationPath h site other) : path = other := by
  induction links generalizing other with
  | source => cases same; rfl
  | expansion _ _ ih =>
    cases same with
    | expansion _ tail => rw [ih tail]

theorem invocation_simple {h : HostGate α β ε μ π} {site : Option ε} {path : List ε}
    (links : InvocationPath h site path) : path.Nodup := by
  induction links with
  | source => simp
  | @expansion head rest known tail ih =>
    refine List.nodup_cons.mpr ⟨?_, ih⟩
    intro cycle
    obtain ⟨others, invocation, lt⟩ := invocation_shrinks tail head cycle
    have same := invocation_unique (InvocationPath.expansion known tail) invocation
    have len := congrArg List.length same
    simp only [List.length_cons] at len
    omega

theorem invocation_indices {h : HostGate α β ε μ π} {site : Option ε} {path : List ε}
    (links : InvocationPath h site path) :
    ParentPath h.rows.expansions.toArray ((site.map h.ids.index).getD GATE_NONE)
      (path.map h.ids.index) := by
  induction links with
  | source => exact .stop
  | @expansion head rest known tail ih =>
    exact .link (search_hit h.ids head known).1 (by simpa using (origin_read h known).1) ih

theorem origin_policy (h : HostGate α β ε μ π) {e : ε} (known : e ∈ h.ids.keys)
    (present : (h.expansion e).macroDef ∈ h.macros.keys) :
    h.rows.references (h.ids.index e) .macroPolicy (h.table.policies (h.ids.index e)) := by
  obtain ⟨row, policy, _⟩ := origin_read h known
  obtain ⟨valid, read⟩ := search_hit h.macros _ present
  refine ⟨(search_hit h.ids e known).1, _, row, valid, ?_⟩
  change (h.macros.keys.map h.packPolicy)[(h.macros.index (h.expansion e).macroDef).toNat]? = _
  rw [List.getElem?_map, read, policy]
  rfl

theorem origin_caller (h : HostGate α β ε μ π) {e : ε} (known : e ∈ h.ids.keys)
    (present : (h.expansion e).caller ∈ h.ceilings.keys) :
    h.rows.references (h.ids.index e) .callerCeiling (h.table.ceiling (h.ids.index e)) := by
  obtain ⟨row, _, ceiling, _⟩ := origin_read h known
  obtain ⟨valid, read⟩ := search_hit h.ceilings _ present
  refine ⟨(search_hit h.ids e known).1, _, row, valid, ?_⟩
  change (h.ceilings.keys.map h.packCaller)[(h.ceilings.index (h.expansion e).caller).toNat]? = _
  rw [List.getElem?_map, read, ceiling]
  rfl

theorem origin_references (h : HostGate α β ε μ π) {e : ε} (valid : ValidOrigin h e)
    {key : UInt64} {a : α} (atKey : h.numbering.auths.keys[key.toNat]? = some a) :
    GateReferences h.rows h.table (h.ids.index e) key := by
  have members := invocation_members valid.path
  have known := members (by simp : e ∈ e :: h.ancestors e)
  have parents := (origin_read h known).2.2.2
  constructor
  · have pos := search_position h.numbering.auths atKey
    have effect := (interned_effect h.numbering a (List.mem_iff_getElem?.mpr ⟨_, atKey⟩)).1
    rw [pos] at effect
    simp [HostGate.rows, HostGate.table, effect]
  · rw [parents]
    exact invocation_indices valid.path
  · rw [parents]
    simpa [HostGate.rows] using (invocation_simple valid.path).length_le_of_subset members
  · rw [parents]
    change ∀ p ∈ (e :: h.ancestors e).map h.ids.index, _
    intro p member
    obtain ⟨origin, seen, rfl⟩ := List.mem_map.mp member
    exact origin_policy h (members seen) (valid.policies origin seen)
  · exact origin_caller h known valid.ceiling

def CoversGraph (t : Dictionary α) (l : GraphLayout) :=
  ∀ key ∈ l.auths, ∃ a, t.keys[key.toNat]? = some a

theorem host_coverage (h : HostGraph α) (limits : HostLimits h) :
    CoversGraph h.auths (h.layout limits) := by
  intro key member
  obtain ⟨a, known, rfl⟩ := List.mem_map.mp member
  exact ⟨a, (search_hit h.auths a known).2⟩

theorem needed_key {l : GraphLayout} {root : DefinitionId} {seeds : List UInt64}
    (known : seeds ⊆ l.auths) {key : UInt64} (need : Required l root seeds key) :
    key ∈ l.auths := by
  rcases need with seed | ⟨_, _, node, chosen, direct | ⟨_, _, rule, _, picked, member⟩⟩
  · exact known seed
  · exact l.direct node (selected_member chosen).1 direct
  · exact l.handler rule (selected_member picked).1 member

def GraphCapacity (l : GraphLayout) (n : Nat) :=
  ∀ root, ∃ space : SearchSpace l root, space.keys.length < n

theorem request_spec (l : GraphLayout) (n : Nat) (capacity : GraphCapacity l n)
    (ids : Dictionary ε) (op : HostOperation ε) :
    let p := op.payload ids
    ∃ ok wanted, OperationSpec l n p.kind p.a p.i p.c p.d ok wanted ∧
      ∀ key, wanted key → key ∈ l.auths := by
  unfold HostOperation.payload
  split
  · rename_i src _
    obtain ⟨space, enough⟩ := capacity src
    exact ⟨_, _, .use src 0 0 space enough, fun _ => needed_key (by simp)⟩
  · rename_i eff src _
    obtain ⟨space, enough⟩ := capacity src
    rcases select_row l.rules RuleRow.id eff with absent | ⟨rule, picked⟩
    · exact ⟨_, _, .missing eff src absent, fun _ => False.elim⟩
    · exact ⟨_, _, .handler eff src rule picked space enough,
        fun _ => needed_key (l.handler rule (selected_member picked).1)⟩
  · exact ⟨_, _, .indirect 0 0 0 0, fun _ => False.elim⟩

theorem host_request (h : HostGate α β ε μ π) (l : GraphLayout) (n : Nat)
    (capacity : GraphCapacity l n) (coverage : CoversGraph h.numbering.auths l)
    (op : HostOperation ε) (valid : ∀ e ∈ op.generated, ValidOrigin h e) :
    GateRequest h.rows h.table l n (op.payload h.ids) := by
  intro _
  obtain ⟨ok, wanted, request, covered⟩ := request_spec l n capacity h.ids op
  refine ⟨ok, wanted, request, ?_⟩
  intro _ id member key need
  rw [projected_origins] at member
  obtain ⟨e, seen, rfl⟩ := List.mem_map.mp member
  obtain ⟨_, atKey⟩ := coverage key (covered key need)
  exact origin_references h (valid e seen) atKey

theorem host_gate (h : HostGate α β ε μ π) (g : HostGraph α) (limits : HostLimits g)
    (same : h.numbering.auths = g.auths) (fits : h.rows.words.size < 2^64)
    (z : GateStops) (idx : IndexStops) (stops : WalkStops) (n : Nat)
    (capacity : GraphCapacity (g.layout limits) n)
    (valid : ∀ op ∈ h.operations, ∀ e ∈ op.generated, ValidOrigin h e) :
    let l := g.layout limits
    let graph := searchCalls l stops n
    Sufficient (fun f => «fg_gate$fuel» f l.words h.rows.words) (runGate z graph l.words h.rows.words) ∧
    GateTrace h.table h.rows.expansions.toArray graph l.words h.rows.words h.rows.addresses 0
      initialScratch (stampRows h.rows.expansions 0 #[]) (runGate z graph l.words h.rows.words) := by
  apply packed_gate h.table h.rows fits z idx stops (g.layout limits) n
  intro op member
  obtain ⟨operation, seen, rfl⟩ := List.mem_map.mp member
  exact host_request h _ n capacity (by rw [same]; exact host_coverage g limits) operation (valid _ seen)

def HostGate.allows (h : HostGate α β ε μ π) (e : ε) (a : α) : Prop :=
  let covered := fun grants : List (α ⊕ β) => .inl a ∈ grants ∨ .inr (h.numbering.effect a) ∈ grants
  covered (h.callerGrants (h.expansion e).caller) ∧
    ∀ p ∈ e :: h.ancestors e, covered (h.macroGrants (h.expansion p).macroDef)

theorem typed_permission (h : HostGate α β ε μ π) {e : ε} (valid : ValidOrigin h e)
    {a : α} (known : a ∈ h.numbering.auths.keys) :
    h.table.permits (h.ids.index e) (h.numbering.auths.index a) ↔ h.allows e a := by
  have members := invocation_members valid.path
  obtain ⟨_, _, ceiling, parents⟩ := origin_read h (members (by simp : e ∈ e :: h.ancestors e))
  have effect : h.table.effect (h.numbering.auths.index a) =
      h.numbering.effects.index (h.numbering.effect a) := by
    simp [HostGate.table, (interned_effect h.numbering a known).1]
  rw [AuthorityTable.permits, ceiling, effect, parents, HostGate.packCaller, interned_grants _ _ known]
  apply and_congr Iff.rfl
  rw [← List.map_cons]
  constructor
  · intro permitted p member
    have allowed := permitted _ (List.mem_map_of_mem member)
    rw [(origin_read h (members member)).2.1, HostGate.packPolicy, interned_grants _ _ known] at allowed
    exact allowed
  · intro allowed id seen
    obtain ⟨p, member, rfl⟩ := List.mem_map.mp seen
    rw [(origin_read h (members member)).2.1, HostGate.packPolicy, interned_grants _ _ known]
    exact allowed p member

theorem typed_operation (h : HostGate α β ε μ π) (fits : h.rows.words.size < 2^64)
    (operation : HostOperation ε) (valid : ∀ e ∈ operation.generated, ValidOrigin h e)
    (row : UInt64) (part : Segment h.rows.words row.toNat (operation.payload h.ids).pack)
    {reqs : Words} {keys : List UInt64} (count : (sq reqs countField).toNat = keys.length)
    (encoding : PackedRecords reqs firstRecord.toNat keys) (room : reqs.size < 2^64)
    (known : ∀ key ∈ keys, ∃ a, h.numbering.auths.keys[key.toNat]? = some a)
    (z : GateStops) (i : UInt64) (s : Scratch) (out : Words) :
    let x := h.rows.words
    let checked := afterCheck z x reqs i row s out
    let run := checkRecords z reqs (wd x (row + originCount)) i out row s x
    (∀ key, key ∈ checked.1.sorted.toList ↔ key ∈ keys) ∧
      (run.2.2 = auditOnly out i checked.1.sorted ↔
        ∀ e ∈ operation.generated, ∀ key ∈ keys, ∀ a,
          h.numbering.auths.keys[key.toNat]? = some a → h.allows e a) := by
  have segments := gate_segments h.rows fits
  obtain ⟨_, _, _, _, _, size, bound, origins⟩ := packed_operation part
  rw [projected_origins] at size bound origins
  have refs : ∀ id ∈ operation.generated.map h.ids.index,
      ∀ key ∈ keys, Recorded h.table h.rows.words h.rows.expansions.toArray id key := by
    intro id member key need
    obtain ⟨e, present, rfl⟩ := List.mem_map.mp member
    obtain ⟨_, atKey⟩ := known key need
    exact packed_references segments (origin_references h (valid e present) atKey)
  let input : GateInput h.table h.rows.words h.rows.expansions.toArray row reqs :=
    ⟨operation.generated.map h.ids.index, keys, by rw [size]; exact (Nat.mod_eq_of_lt bound).symm,
      fun _ _ found => segment_read origins found, count, encoding, room, refs⟩
  obtain ⟨collected, _, decision⟩ := operation_permission (packed_expansions segments)
    z reqs i row s out input
  refine ⟨collected, decision.trans ?_⟩
  constructor
  · intro permitted e member key need a atKey
    have seen := List.mem_iff_getElem?.mpr ⟨_, atKey⟩
    apply (typed_permission h (valid e member) seen).mp
    rw [search_position _ atKey]
    exact permitted _ (List.mem_map_of_mem member) key need
  · intro allowed id member key need
    obtain ⟨e, seen, rfl⟩ := List.mem_map.mp member
    obtain ⟨a, atKey⟩ := known key need
    have ok := (typed_permission h (valid e seen) (List.mem_iff_getElem?.mpr ⟨_, atKey⟩)).mpr
      (allowed e seen key need a atKey)
    rwa [search_position _ atKey] at ok

theorem host_dispatch (h : HostGate α β ε μ π) (fits : h.rows.words.size < 2^64)
    (g : HostGraph α) (limits : HostLimits g) (same : h.numbering.auths = g.auths)
    (operation : HostOperation ε) (valid : ∀ e ∈ operation.generated, ValidOrigin h e)
    (row : UInt64) (part : Segment h.rows.words row.toNat (operation.payload h.ids).pack)
    (z : GateStops) (stops : WalkStops) (n : Nat) (capacity : GraphCapacity (g.layout limits) n)
    (i : UInt64) (s : Scratch) (out : Words) :
    let l := g.layout limits
    let x := h.rows.words
    let graph := searchCalls l stops n
    let reqs := (graphAnswer graph l.words l.index x row s).1
    let checked := afterCheck z x reqs i row s out
    let run := checkRecords z reqs (wd x (row + originCount)) i out row s x
    sq reqs REQ_CODE.toUInt64 = REQ_OK →
      (run.2.2 = auditOnly out i checked.1.sorted ↔
        ∀ e ∈ operation.generated, ∀ key ∈ checked.1.sorted.toList, ∀ a,
          h.numbering.auths.keys[key.toNat]? = some a → h.allows e a) := by
  intro l x graph reqs checked run success
  obtain ⟨ok, wanted, request, covered⟩ := request_spec l n capacity h.ids operation
  obtain ⟨kind, a, b, c, d, _⟩ := packed_operation part
  have spec : RowSpec l n x row ok wanted := by
    rw [RowSpec, kind, a, b, c, d]
    exact request
  obtain ⟨_, status, _, compute⟩ := row_outcome stops s spec
  obtain ⟨entries, _, room, count, encoding, _, coverage⟩ := compute (status.mp success)
  have known : ∀ key ∈ subjectKeys entries, ∃ a, h.numbering.auths.keys[key.toNat]? = some a := by
    intro key member
    rw [same]
    exact host_coverage g limits key (covered key ((coverage key).mp member))
  obtain ⟨keys, decision⟩ := typed_operation h fits operation valid row part count encoding room known
    z i s out
  refine decision.trans ?_
  constructor
  · intro allow e member key seen
    exact allow e member key ((keys key).mp seen)
  · intro allow e member key seen
    exact allow e member key ((keys key).mpr seen)

inductive HostFault where
  | indirect
  | absent (src : HostPosition) (trail : List HostPosition)
  | handler (eff : HostPosition) (trail : List HostPosition)
  | unresolved (src : HostPosition) (note : String) (trail : List HostPosition)

def readFault (notes : List String) (out : Words) : Option (HostFault × Nat) := do
  let tag ← out[REQ_CODE]?
  if tag = REQ_OK then return ← none
  if tag = REQ_UNKNOWN_CALLEE then return (.indirect, REQ_CODE + 1)
  let pkg ← out[FAULT_PACKAGE]?
  let item ← out[FAULT_ITEM]?
  let d := (pkg.toUInt32, item.toUInt32)
  if tag = REQ_MISSING_NODE then
    let (trail, next) ← readTrail out FAULT_PATH
    return (.absent d trail, next)
  if tag = REQ_MISSING_HANDLER_RULE then
    let (trail, next) ← readTrail out FAULT_PATH
    return (.handler d trail, next)
  let index ← out[UNRESOLVED_NOTE]?
  let note ← notes[index.toNat]?
  let (trail, next) ← readTrail out UNRESOLVED_PATH
  return (.unresolved d note trail, next)

def NotesCover (l : GraphLayout) (notes : List String) :=
  ∀ node ∈ l.nodes, ∀ note, GraphEdge.unresolved note ∈ node.edges → note.toNat < notes.length

inductive FaultSource (l : GraphLayout) (notes : List String) : HostFault → Prop where
  | indirect : FaultSource l notes .indirect
  | absent (src : DefinitionId) (trail : List DefinitionId) (missing : src ∉ l.nodes.map (·.id)) :
      FaultSource l notes (.absent (hostDef src) (trail.map hostDef))
  | handler (eff : DefinitionId) (trail : List DefinitionId) (missing : eff ∉ l.rules.map RuleRow.id) :
      FaultSource l notes (.handler (hostDef eff) (trail.map hostDef))
  | unresolved (src : DefinitionId) (note : UInt64) (trail : List DefinitionId) (message : String)
      (edge : ∃ node, PickNode l.nodes src node ∧ GraphEdge.unresolved note ∈ node.edges)
      (text : notes[note.toNat]? = some message) :
      FaultSource l notes (.unresolved (hostDef src) message (trail.map hostDef))

theorem fault_room (header : Words) (trail : List DefinitionId)
    (width : header.size ≤ UNRESOLVED_PATH) (bound : trail.length ≤ GATE_NONE.toNat) :
    (faultWords header trail).size < 2^64 := by
  have size : (faultWords header trail).size = header.size + (pathReport trail).length := by
    simp [faultWords]
  have fits : (faultWords header trail).size < 2^64 := by
    rw [size, pathReport, List.length_cons, step_count]
    have sentinel : GATE_NONE.toNat = UInt32.size - 1 := by decide
    rw [sentinel] at bound
    unfold PATH_STEP_WORDS UNRESOLVED_PATH UInt32.size at *
    omega
  exact fits

theorem fault_trail (header : Words) (trail : List DefinitionId)
    (width : header.size ≤ UNRESOLVED_PATH) (bound : trail.length ≤ GATE_NONE.toNat) :
    readTrail (faultWords header trail) header.size =
      some (trail.map hostDef, (faultWords header trail).size) := by
  have size : (faultWords header trail).size = header.size + (pathReport trail).length := by
    simp [faultWords]
  have fits := fault_room header trail width bound
  rw [size]
  exact decode_trail trail ⟨fits, header.toList, [], by simp [faultWords], by simp⟩

theorem fault_read {l : GraphLayout} {notes : List String} (cover : NotesCover l notes)
    {out : Words} (failure : GraphFailure l out) :
    ∃ fault, readFault notes out = some (fault, out.size) ∧ FaultSource l notes fault := by
  cases failure with
  | indirect =>
    exact ⟨_, by simp [readFault, REQ_CODE, REQ_UNKNOWN_CALLEE, REQ_OK], .indirect⟩
  | missingNode src trail absent bound =>
    have read := fault_trail (faultHeader REQ_MISSING_NODE src) trail (by simp [faultHeader, UNRESOLVED_PATH]) bound
    refine ⟨_, ?_, .absent src trail absent⟩
    simp [readFault, faultWords, faultHeader, REQ_CODE, FAULT_PATH, FAULT_PACKAGE, FAULT_ITEM,
      REQ_MISSING_NODE, REQ_UNKNOWN_CALLEE, REQ_OK, hostDef] at read ⊢
    rw [read]
    rfl
  | missingRule eff trail absent bound =>
    have read := fault_trail (faultHeader REQ_MISSING_HANDLER_RULE eff) trail (by simp [faultHeader, UNRESOLVED_PATH]) bound
    refine ⟨_, ?_, .handler eff trail absent⟩
    simp [readFault, faultWords, faultHeader, REQ_CODE, FAULT_PATH, FAULT_PACKAGE, FAULT_ITEM,
      REQ_MISSING_NODE, REQ_MISSING_HANDLER_RULE, REQ_UNKNOWN_CALLEE, REQ_OK, hostDef] at read ⊢
    rw [read]
    rfl
  | unresolved src note trail edge bound =>
    obtain ⟨node, chosen, member⟩ := edge
    have valid := cover node (selected_member chosen).1 note member
    have read := fault_trail ((faultHeader unresolvedTag src).push note) trail
      (by simp [faultHeader, UNRESOLVED_PATH]) bound
    refine ⟨_, ?_, .unresolved src note trail _ ⟨node, chosen, member⟩ (List.getElem?_eq_getElem valid)⟩
    simp [readFault, faultWords, faultHeader, REQ_CODE, FAULT_PACKAGE, FAULT_ITEM,
      UNRESOLVED_PATH, UNRESOLVED_NOTE, unresolvedTag, REQ_MISSING_NODE, REQ_MISSING_HANDLER_RULE,
      REQ_UNKNOWN_CALLEE, REQ_OK, hostDef, valid] at read ⊢
    rw [read]
    rfl

theorem emitted_fault {l : GraphLayout} {notes : List String} (cover : NotesCover l notes)
    (z : WalkStops) (idx : IndexStops) {n : Nat} {kind a i c d : UInt64}
    {ok : Prop} {wanted : UInt64 → Prop} (op : OperationSpec l n kind a i c d ok wanted)
    (invalid : ¬ok) :
    let out := graphRequirements z idx n l.words kind a i c d
    Sufficient (fun f => «requirements$fuel» f l.words kind a i c d) out ∧
      ∃ fault, readFault notes out = some (fault, out.size) ∧ FaultSource l notes fault := by
  obtain ⟨ready, _, bad, _⟩ := emitted_graph z idx op
  exact ⟨ready, fault_read cover (bad invalid)⟩

theorem gate_fault {l : GraphLayout} {notes : List String} (cover : NotesCover l notes)
    (z : GateStops) (stops : WalkStops) {n : Nat} {x : Words} {row : UInt64}
    (op : UInt64) (s : Scratch) (o : Words)
    {ok : Prop} {wanted : UInt64 → Prop} (spec : RowSpec l n x row ok wanted)
    (generated : wd x (row + originCount) ≠ 0) (invalid : ¬ok) :
    let graph := searchCalls l stops n
    let answer := graphAnswer graph l.words l.index x row s
    let report := answer.1
    runOperation z graph l.words l.index x op row s o =
      ((), {s with bfs := answer.2}, (((o.push REC_FAULT).push op).push report.size.toUInt64) ++ report) ∧
      ∃ fault, readFault notes report = some (fault, report.size) ∧ FaultSource l notes fault := by
  obtain ⟨_, status, bad, _⟩ := row_outcome stops s spec
  refine ⟨?_, fault_read cover (bad invalid)⟩
  rw [operation_branch, ite_eq_right generated]
  exact ite_eq_right (fun good => invalid (status.mp good))

-- A note is numbered when encountered, across nodes as well as edges.
-- Authority numbering and definition coordinates are independent of
-- the note counter.
inductive TextEdge where
  | call (dst : DefinitionId)
  | handler (eff dst : DefinitionId)
  | unresolved (text : String)

def TextEdge.messages : TextEdge → List String
  | .unresolved text => [text]
  | _ => []

def numberEdges : Nat → List TextEdge → List GraphEdge
  | _, [] => []
  | p, .call dst :: rest => .call dst :: numberEdges p rest
  | p, .handler eff dst :: rest => .handler eff dst :: numberEdges p rest
  | p, .unresolved _ :: rest => .unresolved p.toUInt64 :: numberEdges (p + 1) rest

structure TextNode (α : Type) extends HostRule α where
  edges : List TextEdge

def TextNode.messages (n : TextNode α) := n.edges.flatMap TextEdge.messages

def numberNodes : Nat → List (TextNode α) → List (HostNode α)
  | _, [] => []
  | p, n :: rest =>
    ⟨n.toHostRule, numberEdges p n.edges⟩ :: numberNodes (p + n.messages.length) rest

theorem note_edge (before after : List String) (edges : List TextEdge)
    (room : (before ++ edges.flatMap TextEdge.messages ++ after).length < 2^64)
    {note : UInt64} (seen : GraphEdge.unresolved note ∈ numberEdges before.length edges) :
    ∃ message, TextEdge.unresolved message ∈ edges ∧
      (before ++ edges.flatMap TextEdge.messages ++ after)[note.toNat]? = some message := by
  induction edges generalizing before with
  | nil => simp [numberEdges] at seen
  | cons first rest ih =>
    cases first with
    | call dst =>
      simp [numberEdges] at seen
      obtain ⟨message, member, read⟩ := ih before room seen
      exact ⟨message, List.mem_cons_of_mem _ member, read⟩
    | handler eff dst =>
      simp [numberEdges] at seen
      obtain ⟨message, member, read⟩ := ih before room seen
      exact ⟨message, List.mem_cons_of_mem _ member, read⟩
    | unresolved msg =>
      simp only [numberEdges, List.mem_cons, GraphEdge.unresolved.injEq] at seen
      have same : before ++ (TextEdge.unresolved msg :: rest).flatMap TextEdge.messages ++ after =
          (before ++ [msg]) ++ rest.flatMap TextEdge.messages ++ after := by
        simp [TextEdge.messages]
      rw [same] at room ⊢
      rcases seen with rfl | later
      · have bound : before.length < 2^64 := by simp at room; omega
        have cast : before.length.toUInt64.toNat = before.length := Nat.mod_eq_of_lt bound
        exact ⟨msg, by simp, by simp [cast]⟩
      · obtain ⟨message, member, read⟩ := ih (before ++ [msg]) room (by simpa using later)
        exact ⟨message, List.mem_cons_of_mem _ member, read⟩

theorem note_node (before : List String) (nodes : List (TextNode α))
    (room : (before ++ nodes.flatMap TextNode.messages).length < 2^64)
    {row : HostNode α} (atRow : row ∈ numberNodes before.length nodes)
    {note : UInt64} (seen : GraphEdge.unresolved note ∈ row.edges) :
    ∃ src ∈ nodes, src.toHostRule = row.toHostRule ∧
      ∃ message, TextEdge.unresolved message ∈ src.edges ∧
        (before ++ nodes.flatMap TextNode.messages)[note.toNat]? = some message := by
  induction nodes generalizing before with
  | nil => simp [numberNodes] at atRow
  | cons first rest ih =>
    rw [List.flatMap_cons, ← List.append_assoc] at room ⊢
    rw [numberNodes, List.mem_cons] at atRow
    rcases atRow with rfl | later
    · exact ⟨first, by simp, rfl, note_edge before (rest.flatMap TextNode.messages) first.edges room seen⟩
    · obtain ⟨src, member, witness⟩ := ih (before ++ first.messages) room (by simpa using later)
      exact ⟨src, List.mem_cons_of_mem _ member, witness⟩

theorem packed_notes (h : HostGraph α) (limits : HostLimits h) (nodes : List (TextNode α))
    (numbered : h.nodes = numberNodes 0 nodes)
    (room : (nodes.flatMap TextNode.messages).length < 2^64) :
    NotesCover (h.layout limits) (nodes.flatMap TextNode.messages) := by
  intro node atRow note seen
  obtain ⟨row, member, rfl⟩ := List.mem_map.mp atRow
  rw [numbered] at member
  obtain ⟨_, _, _, _, _, read⟩ := note_node [] nodes room member (note := note) seen
  exact (List.getElem?_eq_some_iff.mp read).choose

end Vesper.ForgeCorrespondence

namespace Vesper.ForgeCorrespondence
open TableEquations
open ForgeHost

inductive GateRecord where
  | missingPolicy (expansion : UInt64)
  | missingCeiling (expansion : UInt64)
  | stamp (expansion : UInt64)
  | source (op : UInt64)
  | fault (op : UInt64) (data : List UInt64)
  | exceeds (op origin auth steps : UInt64) (trail : List UInt64) (pairs : List (UInt64 × UInt64))
  | audit (op : UInt64) (keys : List UInt64)

def GateRecord.pack : GateRecord → List UInt64
  | .missingPolicy e => [REC_MISSING_POLICY, e]
  | .missingCeiling e => [REC_MISSING_CEILING, e]
  | .stamp e => [REC_STAMP, e]
  | .source op => [REC_SOURCE, op]
  | .fault op data => REC_FAULT :: op :: data.length.toUInt64 :: data
  | .exceeds op origin auth steps trail pairs =>
    [REC_EXCEEDS, op, origin, auth, steps] ++ trail ++ [pairs.length.toUInt64] ++ pairWords pairs
  | .audit op keys => REC_AUDIT :: op :: keys.length.toUInt64 :: keys

def GateRecord.validFor (l : GraphLayout) : GateRecord → Prop
  | .fault _ data => data.length < 2^64 ∧ GraphFailure l data.toArray
  | .exceeds _ _ _ steps trail pairs =>
    trail.length = steps.toNat * PATH_STEP_WORDS ∧ pairs.length < 2^64 ∧ pairs ≠ []
  | .audit _ keys => keys.length < 2^64
  | _ => True

def readPairs : Nat → List UInt64 → Option (List (UInt64 × UInt64) × List UInt64)
  | 0, words => some ([], words)
  | n + 1, kind :: index :: words => do
    let (tail, rest) ← readPairs n words
    pure ((kind, index) :: tail, rest)
  | _, _ => none

def readGateRecord : List UInt64 → Option (GateRecord × List UInt64)
  | tag :: i :: words =>
    if tag = REC_MISSING_POLICY then some (.missingPolicy i, words)
    else if tag = REC_MISSING_CEILING then some (.missingCeiling i, words)
    else if tag = REC_STAMP then some (.stamp i, words)
    else if tag = REC_SOURCE then some (.source i, words)
    else match words with
      | n :: payload =>
        if tag = REC_FAULT then
          if n.toNat ≤ payload.length then some (.fault i (payload.take n.toNat), payload.drop n.toNat) else none
        else if tag = REC_AUDIT then
          if n.toNat ≤ payload.length then some (.audit i (payload.take n.toNat), payload.drop n.toNat) else none
        else if tag = REC_EXCEEDS then
          match payload with
          | a :: steps :: after =>
            let size := steps.toNat * PATH_STEP_WORDS
            match after.drop size with
            | count :: tail => do
              let (pairs, rest) ← readPairs count.toNat tail
              pure (.exceeds i n a steps (after.take size) pairs, rest)
            | [] => none
          | _ => none
        else none
      | [] => none
  | _ => none

theorem read_pairs (pairs : List (UInt64 × UInt64)) (tail : List UInt64) :
    readPairs pairs.length (pairWords pairs ++ tail) = some (pairs, tail) := by
  induction pairs with
  | nil => rfl
  | cons pair rest ih =>
    change readPairs (rest.length + 1) (pair.1 :: pair.2 :: (pairWords rest ++ tail)) = _
    simp [readPairs, ih]

theorem read_record {l : GraphLayout} {record : GateRecord} (valid : record.validFor l)
    (tail : List UInt64) : readGateRecord (record.pack ++ tail) = some (record, tail) := by
  cases record with
  | missingPolicy | missingCeiling | stamp | source => rfl
  | fault op data =>
    have cast : data.length.toUInt64.toNat = data.length := Nat.mod_eq_of_lt valid.1
    simp [GateRecord.pack, readGateRecord, REC_MISSING_POLICY, REC_MISSING_CEILING, REC_STAMP,
      REC_SOURCE, REC_FAULT, cast]
  | audit op keys =>
    have cast : keys.length.toUInt64.toNat = keys.length := Nat.mod_eq_of_lt valid
    simp [GateRecord.pack, readGateRecord, REC_MISSING_POLICY, REC_MISSING_CEILING, REC_STAMP,
      REC_SOURCE, REC_FAULT, REC_AUDIT, cast]
  | exceeds op origin auth steps trail pairs =>
    obtain ⟨len, size, _⟩ := valid
    have cast : pairs.length.toUInt64.toNat = pairs.length := Nat.mod_eq_of_lt size
    simp [GateRecord.pack, readGateRecord, REC_MISSING_POLICY, REC_MISSING_CEILING, REC_STAMP,
      REC_SOURCE, REC_FAULT, REC_AUDIT, REC_EXCEEDS, ← len, cast, read_pairs]

def readGate : Nat → List UInt64 → Option (List GateRecord)
  | _, [] => some []
  | 0, _ :: _ => none
  | fuel + 1, head :: words => do
    let (record, tail) ← readGateRecord (head :: words)
    let rest ← readGate fuel tail
    pure (record :: rest)

theorem read_positive (record : GateRecord) : record.pack ≠ [] := by
  cases record <;> simp [GateRecord.pack]

theorem read_more {l : GraphLayout} {records : List GateRecord}
    (valid : ∀ record ∈ records, record.validFor l) (fuel : Nat) (room : records.length ≤ fuel) :
    readGate fuel (records.flatMap GateRecord.pack) = some records := by
  induction records generalizing fuel with
  | nil => simp [readGate]
  | cons r rest ih =>
    have one := read_positive r
    have first := read_record (valid r (by simp)) (rest.flatMap GateRecord.pack)
    cases fuel with
    | zero => simp at room
    | succ fuel =>
      have next := ih (fun record member => valid record (by simp [member])) fuel (by simpa using room)
      rw [List.flatMap_cons]
      cases layout : r.pack with
      | nil => exact False.elim (one layout)
      | cons head tail =>
        rw [layout, List.cons_append] at first
        simp [readGate, first, next]

def DenialIndex (r : GateRows) (pair : UInt64 × UInt64) : Prop :=
  if pair.1 = DENIAL_MACRO_EMITS then pair.2.toNat < r.policies.length
  else pair.2.toNat < r.ceilings.length

def GateRecord.indexedBy (r : GateRows) : GateRecord → Prop
  | .missingPolicy i | .missingCeiling i | .stamp i => i.toNat < r.expansions.length
  | .source i | .fault i _ => i.toNat < r.ops.length
  | .audit i keys => i.toNat < r.ops.length ∧ ∀ key ∈ keys, key.toNat < r.effects.length
  | .exceeds i j key _ _ pairs =>
    (∃ op, r.ops[i.toNat]? = some op ∧ j.toNat < op.origins.length) ∧
    key.toNat < r.effects.length ∧ ∀ pair ∈ pairs, DenialIndex r pair

structure ReportIndices (l : GraphLayout) (r : GateRows) (rows : Array ExpansionRow) : Prop where
  authority : ∀ key ∈ l.auths, key.toNat < r.effects.length
  expansions : rows.size = r.expansions.length
  grants : ∀ (i : Nat) row, rows[i]? = some row → ∀ d : Directory, d.field.read row ≠ absentRow →
    (d.field.read row).toNat < (r.grants d).length

theorem index_real (t : Dictionary α) (key : α) (present : t.index key ≠ absentRow) :
    (t.index key).toNat < t.keys.length := by
  have member : key ∈ t.keys := by
    apply Classical.byContradiction
    exact fun h => present ((search_absent t key).mpr h)
  exact (List.getElem?_eq_some_iff.mp (search_hit t key member).2).choose

theorem report_indices (h : HostGate α β ε μ π) (g : HostGraph α) (limits : HostLimits g)
    (same : h.numbering.auths = g.auths) :
    ReportIndices (g.layout limits) h.rows h.rows.expansions.toArray := by
  constructor
  · intro key seen
    obtain ⟨_, read⟩ := host_coverage g limits key seen
    simpa [HostGate.rows, Numbering.authEffects, same] using
      (List.getElem?_eq_some_iff.mp read).choose
  · exact List.size_toArray
  · intro i row seen d present
    rw [List.getElem?_toArray] at seen
    obtain ⟨e, _, rfl⟩ := List.mem_map.mp (List.mem_iff_getElem?.mpr ⟨_, seen⟩)
    cases d with
    | macroPolicy =>
      change _ < (h.macros.keys.map h.packPolicy).length
      rw [List.length_map]
      exact index_real h.macros (h.expansion e).macroDef present
    | callerCeiling =>
      change _ < (h.ceilings.keys.map h.packCaller).length
      rw [List.length_map]
      exact index_real h.ceilings (h.expansion e).caller present

theorem path_row {rows : Array ExpansionRow} {id : UInt64} {path : List UInt64}
    (links : ParentPath rows id path) {p : UInt64} (member : p ∈ path) :
    ∃ row, rows[p.toNat]? = some row := by
  induction links with
  | stop => simp at member
  | link _ read _ ih =>
    rcases List.mem_cons.mp member with rfl | later
    · exact ⟨_, read⟩
    · exact ih later

theorem denial_index {x : Words} {rows : Array ExpansionRow} {l : GraphLayout} {r : GateRows}
    (tab : ExpansionTable x rows) (indices : ReportIndices l r rows)
    {id key : UInt64} {d : Directory} {row : ExpansionRow}
    (read : rows[id.toNat]? = some row) :
    ∀ pair ∈ deniedPair x d id key, DenialIndex r pair := by
  intro pair seen
  unfold deniedPair at seen
  split at seen
  · simp at seen
  · obtain rfl := List.mem_singleton.mp seen
    rename_i denied
    have valid : d.field.read row ≠ absentRow := by
      intro absent
      simp [checked, expansion_field tab read, absent] at denied
    have limit := indices.grants _ row read d valid
    rw [expansion_field tab read]
    cases d <;> exact limit

theorem denials_indexed {x : Words} {rows : Array ExpansionRow} {l : GraphLayout} {r : GateRows}
    {t : AuthorityTable} (tab : ExpansionTable x rows) (indices : ReportIndices l r rows)
    {id key : UInt64} (valid : Routed t rows id) :
    ∀ pair ∈ denialPairs x key id (id :: t.parents id), DenialIndex r pair := by
  intro pair seen
  rcases List.mem_append.mp seen with policies | caller
  · obtain ⟨p, member, entry⟩ := List.mem_flatMap.mp policies
    obtain ⟨row, seen⟩ := path_row valid.links member
    exact denial_index tab indices seen pair entry
  · obtain ⟨row, seen⟩ := path_row valid.links (by simp : id ∈ id :: t.parents id)
    exact denial_index tab indices seen pair caller

theorem spec_key {l : GraphLayout} {n : Nat} {kind a i c d : UInt64} {ok : Prop} {wanted : UInt64 → Prop}
    (spec : OperationSpec l n kind a i c d ok wanted) : ∀ key, wanted key → key ∈ l.auths := by
  cases spec with
  | indirect | missing => exact fun _ => False.elim
  | use => exact fun _ => needed_key (by simp)
  | handler _ _ rule picked => exact fun _ => needed_key (l.handler rule (selected_member picked).1)

def IndexedOperations (h : GateRows) (x : Words) (i : UInt64) (ops : List UInt64) :=
  ∀ k p, ops[k]? = some p → ∃ op, h.ops[i.toNat + k]? = some op ∧
    (wd x (p + originCount)).toNat = op.origins.length

theorem indexed_operations {h : GateRows} (parts : GateSegments h) :
    IndexedOperations h h.words 0 h.addresses ∧ h.ops.length < 2^64 := by
  obtain ⟨dir, get⟩ := run_table OperationPayload.pack h.ops h.operationBase parts.operations
  have bound := segment_bound dir
  rw [run_count] at bound
  refine ⟨?_, by omega⟩
  intro k p found
  have pos := (List.getElem?_eq_some_iff.mp found).choose
  rw [GateRows.addresses, run_count] at pos
  obtain ⟨start, offset, _, payload⟩ := get k _ (List.getElem?_eq_getElem pos)
  rw [GateRows.addresses, offset] at found
  cases found
  obtain ⟨_, _, _, _, _, count, room, _⟩ := packed_operation payload
  exact ⟨h.ops[k], by simp [pos], by rw [count]; exact Nat.mod_eq_of_lt room⟩

def GateDelta (l : GraphLayout) (h : GateRows) (before after : Words) : Prop :=
  ∃ records : List GateRecord, (∀ record ∈ records, record.validFor l ∧ record.indexedBy h) ∧
    after.toList = before.toList ++ records.flatMap GateRecord.pack

theorem delta_none (l : GraphLayout) (h : GateRows) (o : Words) : GateDelta l h o o :=
  ⟨[], by simp, by simp⟩

theorem delta_single {l : GraphLayout} {h : GateRows} {o out : Words} (r : GateRecord) (valid : r.validFor l) (indexed : r.indexedBy h)
    (append : out.toList = o.toList ++ r.pack) : GateDelta l h o out :=
  ⟨[r], by simpa using And.intro valid indexed, by simpa using append⟩

theorem delta_then {l : GraphLayout} {h : GateRows} {a b c : Words}
    (first : GateDelta l h a b) (next : GateDelta l h b c) : GateDelta l h a c := by
  obtain ⟨xs, well, first⟩ := first
  obtain ⟨ys, fine, next⟩ := next
  exact ⟨xs ++ ys, fun r h => (List.mem_append.mp h).elim (well r) (fine r), by simp [first, next]⟩

theorem read_exact {l : GraphLayout} {out : Words} {records : List GateRecord}
    (valid : ∀ record ∈ records, record.validFor l) (emitted : out.toList = records.flatMap GateRecord.pack) :
    readGate out.size out.toList = some records := by
  have bound : ∀ rs : List GateRecord, rs.length ≤ (rs.flatMap GateRecord.pack).length := by
    intro rs
    induction rs with
    | nil => simp
    | cons r rest ih =>
      have pos := List.length_pos_iff.mpr (read_positive r)
      rw [List.length_cons, List.flatMap_cons, List.length_append]
      omega
  rw [emitted]
  apply read_more valid
  simpa [← emitted] using bound records

theorem read_delta {l : GraphLayout} {h : GateRows} {out : Words} (delta : GateDelta l h #[] out) :
    ∃ records, readGate out.size out.toList = some records ∧ out.toList = records.flatMap GateRecord.pack ∧
      ∀ record ∈ records, record.validFor l ∧ record.indexedBy h := by
  obtain ⟨records, valid, emitted⟩ := delta
  simp at emitted
  exact ⟨records, read_exact (fun r member => (valid r member).1) emitted, emitted, valid⟩

def StampEffects (rows : List ExpansionRow) (i : UInt64) (records : List GateRecord) : Prop :=
  ∀ (k : Nat) (row : ExpansionRow), rows[k]? = some row →
    (row.policy = absentRow → GateRecord.missingPolicy (i + k.toUInt64) ∈ records) ∧
    (row.ceiling = absentRow → GateRecord.missingCeiling (i + k.toUInt64) ∈ records) ∧
    (row.policy ≠ absentRow → row.ceiling ≠ absentRow → GateRecord.stamp (i + k.toUInt64) ∈ records)

theorem stamp_head (l : GraphLayout) (h : GateRows) (row : ExpansionRow) (i : UInt64) (o : Words)
    (present : i.toNat < h.expansions.length) :
    ∃ records : List GateRecord, (∀ r ∈ records, r.validFor l ∧ r.indexedBy h) ∧
      (stampRow i row.policy row.ceiling o).toList = o.toList ++ records.flatMap GateRecord.pack ∧
      StampEffects [row] i records := by
  have resolve (records : List GateRecord) :
      StampEffects [row] i records ↔
      (row.policy = absentRow → GateRecord.missingPolicy i ∈ records) ∧
      (row.ceiling = absentRow → GateRecord.missingCeiling i ∈ records) ∧
      (row.policy ≠ absentRow → row.ceiling ≠ absentRow → GateRecord.stamp i ∈ records) := by
    constructor
    · intro all
      simpa using all 0 row rfl
    · intro one k r read
      cases k with
      | zero => obtain rfl := Option.some.inj read; simpa using one
      | succ k => simp at read
  refine ⟨if row.policy = absentRow then
      if row.ceiling = absentRow then [.missingPolicy i, .missingCeiling i] else [.missingPolicy i]
    else if row.ceiling = absentRow then [.missingCeiling i] else [.stamp i], ?_⟩
  by_cases p : row.policy = absentRow <;> by_cases c : row.ceiling = absentRow
  all_goals simp [resolve, p, c, stampRow, GateRecord.pack, GateRecord.validFor,
    GateRecord.indexedBy, present, missingPolicyTag, missingCeilingTag, stampTag,
    REC_MISSING_POLICY, REC_MISSING_CEILING, REC_STAMP]

theorem stamp_cover (l : GraphLayout) (h : GateRows) (rows : List ExpansionRow) (i : UInt64) (o : Words)
    (capacity : h.expansions.length ≤ GATE_NONE.toNat) (room : i.toNat + rows.length ≤ h.expansions.length) :
    ∃ records : List GateRecord, (∀ r ∈ records, r.validFor l ∧ r.indexedBy h) ∧
      (stampRows rows i o).toList = o.toList ++ records.flatMap GateRecord.pack ∧ StampEffects rows i records := by
  induction rows generalizing i o with
  | nil => exact ⟨[], by simp [stampRows, StampEffects]⟩
  | cons row rest ih =>
    rw [List.length_cons] at room
    have present : i.toNat < h.expansions.length := by omega
    have live : i < GATE_NONE := by rw [UInt64.lt_iff_toNat_lt]; omega
    obtain ⟨first, well, head, covers⟩ := stamp_head l h row i o present
    obtain ⟨later, good, after, more⟩ := ih (i + 1) (stampRow i row.policy row.ceiling o)
      (by rw [index_next live]; omega)
    refine ⟨first ++ later, fun r m => (List.mem_append.mp m).elim (well r) (good r),
      by simp [stampRows, after, head], ?_⟩
    intro k r read
    cases k with
    | zero =>
      obtain ⟨p, c, s⟩ := covers 0 r read
      exact ⟨fun a => List.mem_append_left _ (p a), fun a => List.mem_append_left _ (c a),
        fun a b => List.mem_append_left _ (s a b)⟩
    | succ k =>
      obtain ⟨p, c, s⟩ := more k r read
      rw [show i + (k + 1).toUInt64 = i + 1 + k.toUInt64 by
        rw [UInt64.add_assoc, Nat.add_comm k, Nat.toUInt64_eq, UInt64.ofNat_add]; rfl]
      exact ⟨fun a => List.mem_append_right _ (p a), fun a => List.mem_append_right _ (c a),
        fun a b => List.mem_append_right _ (s a b)⟩

theorem delta_stamps (l : GraphLayout) (h : GateRows) (rows : List ExpansionRow) (i : UInt64) (o : Words)
    (capacity : h.expansions.length ≤ GATE_NONE.toNat) (room : i.toNat + rows.length ≤ h.expansions.length) :
    GateDelta l h o (stampRows rows i o) := by
  obtain ⟨records, well, emitted, _⟩ := stamp_cover l h rows i o capacity room
  exact ⟨records, well, emitted⟩

theorem fault_size {l : GraphLayout} {out : Words} (failure : GraphFailure l out) :
    out.size < 2^64 := by
  cases failure with
  | indirect => decide
  | missingNode _ _ _ room | missingRule _ _ _ room | unresolved _ _ _ _ room =>
    exact fault_room _ _ (by simp [UNRESOLVED_PATH, faultHeader]) room

theorem delta_fault (o : Words) (i : UInt64) {l : GraphLayout} {h : GateRows} {out : Words}
    (failure : GraphFailure l out) (indexed : i.toNat < h.ops.length) :
    GateDelta l h o ((((o.push REC_FAULT).push i).push out.size.toUInt64) ++ out) := by
  apply delta_single (.fault i out.toList)
  · exact ⟨by simpa using fault_size failure, by simpa⟩
  · exact indexed
  · simp [GateRecord.pack]

def HasWitness (reqs : Words) (p : UInt64) : Prop :=
  ∃ steps path, WitnessRecord reqs p (sq reqs p) steps path

theorem offset_witness {reqs : Words} {pos : Nat} {keys : List UInt64}
    (encoded : PackedRecords reqs pos keys) (fits : reqs.size < 2^64) :
    ∀ p ∈ offsets reqs pos.toUInt64 keys.length, HasWitness reqs p := by
  induction encoded with
  | done => simp [offsets]
  | @more pos a steps rest head length bound _ ih =>
    obtain ⟨cast, next⟩ := advance_record fits length bound
    unfold recordHeader witnessWidth at bound
    intro p member
    rw [List.length_cons, offsets, next] at member
    rcases List.mem_cons.mp member with rfl | later
    · let path := (reqs.toList.drop (pos + recordHeader)).take (steps.toNat * PATH_STEP_WORDS)
      have len : path.length = steps.toNat * PATH_STEP_WORDS := by
        simp only [path, List.length_take, List.length_drop, Array.length_toList]
        unfold recordHeader PATH_STEP_WORDS
        omega
      have read : sq reqs pos.toUInt64 = a := word_present (by rwa [cast])
      refine ⟨steps, path, fits, by rw [cast, len]; exact bound,
        by rwa [read, cast], by rwa [cast], len, ?_⟩
      intro j w atWord
      have valid := (List.getElem?_eq_some_iff.mp atWord).choose
      rw [len] at valid
      simpa [path, List.getElem?_take, valid, cast] using atWord
    · exact ih p later

theorem ordered_witness {reqs : Words} {keys : List UInt64}
    (count : (sq reqs countField).toNat = keys.length)
    (encoded : PackedRecords reqs firstRecord.toNat keys) (fits : reqs.size < 2^64)
    (stop : SearchResume) (exhausted : OrderResume) (sorted scratch : Words)
    (room : sorted.size < 2^64) :
    ∀ p ∈ (ordered stop exhausted reqs sorted scratch).2.toList, HasWitness reqs p := by
  rw [(emitted_order stop exhausted 0 reqs sorted scratch room).2, count]
  intro p member
  obtain ⟨_, _, found⟩ := List.mem_filterMap.mp member
  exact offset_witness encoded fits p (List.mem_of_find?_eq_some found)

theorem delta_record {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow}
    (l : GraphLayout) {h : GateRows} (tab : ExpansionTable x rows) (capacity : rows.size ≤ GATE_NONE.toNat)
    (indices : ReportIndices l h rows)
    (id pos op origin : UInt64) (scratch d o reqs : Words) (policy : PolicyResume)
    (originAt : ∃ p, h.ops[op.toNat]? = some p ∧ origin.toNat < p.origins.length)
    (keyAt : (sq reqs pos).toNat < h.effects.length)
    (valid : Routed t rows id) (witness : HasWitness reqs pos) :
    let c := (ancestorChain x id scratch).2
    GateDelta l h o (runRequirement policy x reqs pos op origin c d o).2.2 := by
  let c := (ancestorChain x id scratch).2
  have path := recorded_path tab valid.links valid.room scratch
  have size : c.size = (id :: t.parents id).length := by rw [← path]; simp [c]
  have room := valid.room
  have sentinel : GATE_NONE.toNat = UInt32.size - 1 := by decide
  rw [sentinel] at capacity
  have fits : denialWords * (c.size + 1) < 2^64 := by
    unfold denialWords UInt32.size at *
    omega
  obtain ⟨steps, trail, record⟩ := witness
  have positive : 0 < c.size := by rw [size]; simp
  have printed := (emitted_rejection record op origin x c d o policy positive fits).2
  let pairs := denialPairs x (sq reqs pos) (sq c 0) c.toList
  by_cases clean : pairs = []
  · have same : (runRequirement policy x reqs pos op origin c d o).2.2 = o := by
      apply Array.toList_inj.mp
      rw [printed, hostRejection, ite_eq_left clean, List.append_nil]
    change GateDelta l h o (runRequirement policy x reqs pos op origin c d o).2.2
    rw [same]
    exact delta_none _ _ _
  · have bounded : pairs.length < 2^64 := by
      have limit : pairs.length ≤ c.toList.length + 1 := pair_bound _ _ _ _
      change pairs.length ≤ c.size + 1 at limit
      unfold denialWords at fits
      omega
    have denied : ∀ pair ∈ pairs, DenialIndex h pair := by
      have root : sq c 0 = id := word_present (by rw [← Array.getElem?_toList, path]; rfl)
      unfold pairs
      rw [root, path]
      exact denials_indexed tab indices (key := sq reqs pos) valid
    exact delta_single (.exceeds op origin (sq reqs pos) steps trail pairs)
      ⟨record.length, bounded, clean⟩ ⟨originAt, keyAt, denied⟩ (by rw [printed, hostRejection, ite_eq_right clean]; rfl)

theorem delta_records {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow}
    (l : GraphLayout) {h : GateRows} (tab : ExpansionTable x rows) (capacity : rows.size ≤ GATE_NONE.toNat)
    (indices : ReportIndices l h rows)
    (stop : RecordResume) (policy : PolicyResume)
    (resume : OriginResume) (id i j limit n op row : UInt64)
    (scratch d order o reqs : Words) (positions : List UInt64)
    (room : i.toNat + positions.length = limit.toNat)
    (read : ∀ k p, positions[k]? = some p → order[i.toNat + k]? = some p)
    (originAt : ∃ p, h.ops[op.toNat]? = some p ∧ j.toNat < p.origins.length)
    (keyAt : ∀ p ∈ positions, (sq reqs p).toNat < h.effects.length)
    (valid : ∀ _ ∈ positions, Routed t rows id)
    (witness : ∀ p ∈ positions, HasWitness reqs p)
    (next : ∀ c d out, GateDelta l h out (resume (j + 1) n c d op order out reqs row x).2.2.2) :
    let c := (ancestorChain x id scratch).2
    let run := runRecords stop policy resume (positions.length + 1)
    GateDelta l h o (run i j limit n j c d op order o reqs row x).2.2.2 := by
  induction positions generalizing i d o with
  | nil =>
    have done : ¬ i < limit := by simp [UInt64.lt_iff_toNat_lt, ← room]
    simp only [List.length_nil, runRecords, «open_$block_dispatch_requirements_4»,
      «open_$block_dispatch_requirements_6», «open_$block_dispatch_requirements_8»,
      Id.run, pure, done, decide_false, Bool.false_eq_true, ↓reduceIte]
    simpa using next (ancestorChain x id scratch).2 d o
  | cons p rest ih =>
    simp only [List.length_cons] at room ⊢
    have more : i < limit := by rw [UInt64.lt_iff_toNat_lt]; omega
    have head : sq order i = p := word_present (by simpa using read 0 p (by simp))
    have check := delta_record l tab capacity indices id p op j scratch d o reqs policy originAt
      (keyAt p (by simp)) (valid p (by simp))
      (witness p (by simp))
    let result := runRequirement policy x reqs p op j (ancestorChain x id scratch).2 d o
    have tail := ih (i + 1) result.2.1 result.2.2 (by rw [index_next more]; omega) (by
        intro k v h
        rw [index_next more, show i.toNat + 1 + k = i.toNat + (k + 1) by omega]
        exact read (k + 1) v (by simpa)) (fun q h => keyAt q (by simp [h]))
        (fun q h => valid q (by simp [h]))
        (fun q h => witness q (by simp [h]))
    rw [runRecords]
    simp only [«open_$block_dispatch_requirements_4», «open_$block_dispatch_requirements_5»,
      «open_$block_dispatch_requirements_7», Id.run, pure, more, decide_true, ↓reduceIte, head]
    exact delta_then check tail

theorem delta_origins {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow}
    (l : GraphLayout) {h : GateRows} (tab : ExpansionTable x rows) (capacity : rows.size ≤ GATE_NONE.toNat)
    (indices : ReportIndices l h rows)
    (done : OriginResume) (stop : RecordResume)
    (policy : PolicyResume) (j n op row : UInt64) (c d order o reqs : Words)
    (originAt : ∃ p, h.ops[op.toNat]? = some p ∧ n.toNat = p.origins.length)
    (keyAt : ∀ p ∈ order.toList, (sq reqs p).toNat < h.effects.length)
    (fits : order.size < 2^64) (origins : List UInt64) (room : j.toNat + origins.length = n.toNat)
    (read : ∀ k id, origins[k]? = some id → x[row.toNat + firstOrigin.toNat + (j.toNat + k)]? = some id)
    (witness : ∀ p ∈ order.toList, HasWitness reqs p)
    (valid : ∀ id ∈ origins, ∀ _ ∈ order.toList, Routed t rows id) :
    let run := runOrigins done stop policy (origins.length + 1)
    GateDelta l h o (run j n c d op order o reqs row x).2.2.2 := by
  induction origins generalizing j c d o with
  | nil =>
    have ended : ¬ j < n := by simp [UInt64.lt_iff_toNat_lt, ← room]
    simp only [List.length_nil, runOrigins, «open_$block_dispatch_requirements_1»,
      «open_$block_dispatch_requirements_3», Id.run, pure, ended, decide_false, Bool.false_eq_true, ↓reduceIte]
    exact delta_none _ _ _
  | cons id rest ih =>
    simp only [List.length_cons] at room ⊢
    have more : j < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have head : wd x (row + firstOrigin + j) = id := by
      have present := read 0 id (by simp)
      simp only [Nat.add_zero] at present
      have within := (Array.getElem?_eq_some_iff.mp present).choose
      have length := tab.fits
      apply word_present
      rwa [UInt64.toNat_add, UInt64.toNat_add, Nat.mod_eq_of_lt (by omega), Nat.mod_eq_of_lt (by omega)]
    have next := delta_records l tab capacity indices stop policy (runOrigins done stop policy (rest.length + 1))
      id 0 j order.size.toUInt64 n op row c d order o reqs order.toList
      (by simp [Nat.toUInt64_eq, Nat.mod_eq_of_lt fits]) (by simp) (by
        obtain ⟨p, member, len⟩ := originAt
        exact ⟨p, member, by omega⟩) keyAt (valid id (by simp)) witness (by
        intro c' d' out
        exact ih (j + 1) c' d' out (by rw [index_next more]; omega) (by
          intro k v h
          rw [index_next more, show j.toNat + 1 + k = j.toNat + (k + 1) by omega]
          exact read (k + 1) v (by simpa)) (fun e h => valid e (by simp [h])))
    rw [runOrigins]
    simp only [«open_$block_dispatch_requirements_1», «open_$block_dispatch_requirements_2»,
      Id.run, pure, more, decide_true, ↓reduceIte, ← show firstOrigin = 6 from rfl, head]
    simpa only [Array.length_toList] using next



theorem delta_check {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow}
    (l : GraphLayout) {h : GateRows} (tab : ExpansionTable x rows) (capacity : rows.size ≤ GATE_NONE.toNat)
    (indices : ReportIndices l h rows)
    (z : GateStops) (reqs : Words) (op row : UInt64)
    (s : Scratch) (o : Words) (input : TraversalInput t x rows row reqs)
    (originAt : ∃ p, h.ops[op.toNat]? = some p ∧ (wd x (row + originCount)).toNat = p.origins.length)
    (keyAt : ∀ key ∈ input.keys, key.toNat < h.effects.length) :
    GateDelta l h o (checkRecords z reqs (wd x (row + originCount)) op o row s x).2.2 := by
  let sorted := (collectKeys z.shift z.insert z.keys reqs s.sorted).2
  let order := (ordered z.search z.order reqs sorted s.order).2
  have fits : sorted.size < 2^64 :=
    (emitted_keys z.shift z.insert z.keys reqs s.sorted input.keys input.count input.encoded input.size).2.1
  have small : order.size < 2^64 := by
    rw [← Array.length_toList, (emitted_order z.search z.order 0 reqs sorted s.order fits).2]
    exact Nat.lt_of_le_of_lt (List.length_filterMap_le _ _) (by simpa using fits)
  have valid : ∀ id ∈ input.origins, ∀ _ ∈ order.toList, Routed t rows id := by
    intro id member p seen
    have key := order_coverage z.search z.order reqs sorted s.order input.keys
      input.count input.encoded input.size fits (sq reqs p)
    exact input.valid id member _ (key.mp (List.mem_map_of_mem seen)).2
  have orderedKeys : ∀ p ∈ order.toList, (sq reqs p).toNat < h.effects.length := by
    intro p seen
    have key := order_coverage z.search z.order reqs sorted s.order input.keys
      input.count input.encoded input.size fits (sq reqs p)
    exact keyAt _ (key.mp (List.mem_map_of_mem seen)).2
  have witness := ordered_witness input.count input.encoded input.size z.search z.order sorted s.order fits
  have trace := delta_origins l tab capacity indices z.origins z.records z.policy 0 (wd x (row + originCount)) op row
    s.ancestors s.denials order o reqs originAt orderedKeys small input.origins (by simp [input.room])
    (by simpa using input.read) witness valid
  rw [input.room] at trace
  rw [audited_check z x reqs op row s o fits]
  let result := afterCheck z x reqs op row s o
  refine delta_then (b := result.2) ?_ ?_
  · exact trace
  · apply delta_single (.audit op sorted.toList)
    · exact (by simpa using fits : sorted.toList.length < 2^64)
    · obtain ⟨_, atRow, _⟩ := originAt
      refine ⟨(List.getElem?_eq_some_iff.mp atRow).choose, ?_⟩
      intro key member
      exact keyAt key ((emitted_keys z.shift z.insert z.keys reqs s.sorted input.keys input.count
        input.encoded input.size).2.2 key |>.mp member)
    · change (auditOnly result.2 op sorted).toList = _
      simp [auditOnly, auditHeader, GateRecord.pack]

structure RoutedOrigins (t : AuthorityTable) (x : Words) (rows : Array ExpansionRow)
    (row : UInt64) where
  origins : List UInt64
  room : origins.length = (wd x (row + originCount)).toNat
  read : ∀ k id, origins[k]? = some id → x[row.toNat + firstOrigin.toNat + k]? = some id
  valid : ∀ id ∈ origins, Routed t rows id

def TraversalRows (l : GraphLayout) (n : Nat) (t : AuthorityTable) (rows : Array ExpansionRow)
    (x : Words) (ops : List UInt64) :=
  ∀ row ∈ ops, wd x (row + originCount) ≠ 0 →
    ∃ ok wanted, RowSpec l n x row ok wanted ∧ (ok → Nonempty (RoutedOrigins t x rows row))

theorem delta_operations {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow}
    (l : GraphLayout) {h : GateRows} (tab : ExpansionTable x rows) (capacity : rows.size ≤ GATE_NONE.toNat)
    (indices : ReportIndices l h rows)
    (z : GateStops) (stops : WalkStops) (n : Nat) (ops : List UInt64)
    (i : UInt64) (s : Scratch) (o : Words) (inputs : TraversalRows l n t rows x ops)
    (positions : IndexedOperations h x i ops) (size : h.ops.length < 2^64) :
    GateDelta l h o (walkOperations z (searchCalls l stops n) l.words x ops i s o) := by
  induction ops generalizing i s o with
  | nil => exact delta_none _ _ _
  | cons row rest ih =>
    have tail : TraversalRows l n t rows x rest := fun p member => inputs p (by simp [member])
    have originAt : ∃ op, h.ops[i.toNat]? = some op ∧
        (wd x (row + originCount)).toNat = op.origins.length := by simpa using positions 0 row rfl
    obtain ⟨op, atRow, len⟩ := originAt
    have pos := (List.getElem?_eq_some_iff.mp atRow).choose
    have live : (i + 1).toNat = i.toNat + 1 := by
      rw [UInt64.toNat_add, UInt64.toNat_one, Nat.mod_eq_of_lt (by omega)]
    have later : IndexedOperations h x (i + 1) rest := by
      intro k p member
      rw [live, show i.toNat + 1 + k = i.toNat + (k + 1) by omega]
      exact positions (k + 1) p member
    rw [walkOperations, operation_branch]
    by_cases source : wd x (row + originCount) = 0
    · rw [ite_eq_left source]
      refine delta_then ?_ (ih _ _ _ tail later)
      exact delta_single (.source i) trivial pos (by simp [GateRecord.pack])
    rw [ite_eq_right source]
    obtain ⟨ok, wanted, spec, origins⟩ := inputs row (by simp) source
    obtain ⟨_, status, failed, records⟩ := row_outcome stops s spec
    let answer := graphAnswer (searchCalls l stops n) l.words l.index x row s
    rw [show (searchCalls l stops n).index l.words = l.index from rfl]
    by_cases valid : ok
    · have success := status.mpr valid
      obtain ⟨entries, _, room, count, encoding, _, keys⟩ := records valid
      obtain ⟨origin⟩ := origins valid
      let input : TraversalInput t x rows row answer.1 :=
        ⟨origin.origins, subjectKeys entries, origin.room, origin.read, count, encoding, room,
          fun id member _ _ => origin.valid id member⟩
      unfold operationAnswer
      rw [ite_eq_left success]
      exact delta_then (delta_check l tab capacity indices z answer.1 i row {s with bfs := answer.2} o input
        ⟨op, atRow, len⟩ (fun key seen => indices.authority key (spec_key spec key ((keys key).mp seen))))
        (ih _ _ _ tail later)
    · unfold operationAnswer
      have failure : sq answer.1 REQ_CODE.toUInt64 ≠ REQ_OK := fun clean => valid (status.mp clean)
      rw [ite_eq_right failure]
      exact delta_then (delta_fault o i (failed valid) pos) (ih _ _ _ tail later)

theorem routed_origin (h : HostGate α β ε μ π) {e : ε}
    (path : InvocationPath h (some e) (e :: h.ancestors e)) :
    Routed h.table h.rows.expansions.toArray (h.ids.index e) := by
  have members := invocation_members path
  have known := members (by simp : e ∈ e :: h.ancestors e)
  have parents := (origin_read h known).2.2.2
  constructor
  · rw [parents]
    exact invocation_indices path
  · rw [parents]
    simpa [HostGate.rows] using (invocation_simple path).length_le_of_subset members

theorem host_traversal (h : HostGate α β ε μ π) (l : GraphLayout) (n : Nat)
    (parts : GateSegments h.rows) (capacity : GraphCapacity l n)
    (paths : ∀ op ∈ h.operations, ∀ e ∈ op.generated, InvocationPath h (some e) (e :: h.ancestors e)) :
    TraversalRows l n h.table h.rows.expansions.toArray h.rows.words h.rows.addresses := by
  intro p member _
  obtain ⟨op, seen, payload⟩ := (packed_operations parts).2 p member
  obtain ⟨operation, present, rfl⟩ := List.mem_map.mp seen
  obtain ⟨ok, wanted, request, _⟩ := request_spec l n capacity h.ids operation
  obtain ⟨kind, a, i, c, d, size, bound, origins⟩ := packed_operation payload
  rw [projected_origins] at size bound origins
  refine ⟨ok, wanted, by rw [RowSpec, kind, a, i, c, d]; exact request, ?_⟩
  intro _
  refine ⟨⟨operation.generated.map h.ids.index, by rw [size]; exact (Nat.mod_eq_of_lt bound).symm,
    fun _ _ found => segment_read origins found, ?_⟩⟩
  intro id member
  obtain ⟨e, found, rfl⟩ := List.mem_map.mp member
  exact routed_origin h (paths _ present e found)

theorem traversal_ready {t : AuthorityTable} {x : Words} {rows : Array ExpansionRow} {ops : List UInt64}
    (l : GraphLayout) (tab : ExpansionTable x rows) (table : OperationTable x ops)
    (z : GateStops) (idx : IndexStops) (stops : WalkStops) (n : Nat)
    (inputs : TraversalRows l n t rows x ops) :
    Sufficient (fun f => «fg_gate$fuel» f l.words x) (runGate z (searchCalls l stops n) l.words x) := by
  apply gate_ready (t := t) tab table
  · have index := (emitted_index idx (packGraph l.nodes l.rules)).2
    rw [packed_index idx l.nodes l.rules l.fits] at index
    exact index
  · intro row found live s
    obtain ⟨_, _, spec, _⟩ := inputs row found live
    exact (row_outcome stops s spec).1
  · intro row found live s _ success
    obtain ⟨_, _, spec, origins⟩ := inputs row found live
    obtain ⟨_, status, _, records⟩ := row_outcome stops s spec
    have ok := status.mp success
    obtain ⟨entries, _, room, count, encoding, _, _⟩ := records ok
    obtain ⟨origin⟩ := origins ok
    exact ⟨⟨origin.origins, subjectKeys entries, origin.room, origin.read, count, encoding, room,
      fun id member _ _ => origin.valid id member⟩⟩

theorem host_report (h : HostGate α β ε μ π) (g : HostGraph α) (limits : HostLimits g)
    (same : h.numbering.auths = g.auths) (fits : h.rows.words.size < 2^64)
    (z : GateStops) (idx : IndexStops) (stops : WalkStops) (n : Nat)
    (capacity : GraphCapacity (g.layout limits) n)
    (valid : ∀ op ∈ h.operations, ∀ e ∈ op.generated, InvocationPath h (some e) (e :: h.ancestors e)) :
    let l := g.layout limits
    let graph := searchCalls l stops n
    let out := runGate z graph l.words h.rows.words
    Sufficient (fun f => «fg_gate$fuel» f l.words h.rows.words) out ∧
      ∃ records, readGate out.size out.toList = some records ∧
        out.toList = records.flatMap GateRecord.pack ∧
        StampEffects h.rows.expansions 0 records ∧ ∀ record ∈ records, record.validFor l ∧ record.indexedBy h.rows := by
  let l := g.layout limits
  have parts := gate_segments h.rows fits
  obtain ⟨table, _⟩ := packed_operations parts
  have tab := packed_expansions parts
  have bound : h.rows.expansions.toArray.size ≤ GATE_NONE.toNat := by
    simpa [HostGate.rows] using h.ids.room
  have inputs := host_traversal h l n parts capacity valid
  refine ⟨traversal_ready l tab table z idx stops n inputs, ?_⟩
  rw [gate_directory tab table]
  obtain ⟨addresses, total⟩ := indexed_operations parts
  rw [List.toList_toArray]
  have limit : h.rows.expansions.length ≤ GATE_NONE.toNat := by simpa using bound
  obtain ⟨first, well, packed, cover⟩ := stamp_cover l h.rows h.rows.expansions 0 #[] limit (by simp)
  obtain ⟨more, valid, after⟩ := delta_operations l tab bound (report_indices h g limits same) z stops n _
    0 initialScratch (stampRows h.rows.expansions 0 #[]) inputs addresses total
  have layout : (walkOperations z (searchCalls l stops n) l.words h.rows.words h.rows.addresses
      0 initialScratch (stampRows h.rows.expansions 0 #[])).toList =
      (first ++ more).flatMap GateRecord.pack := by simp [after, packed]
  have checked : ∀ r ∈ first ++ more, r.validFor l ∧ r.indexedBy h.rows :=
    fun r m => (List.mem_append.mp m).elim (well r) (valid r)
  refine ⟨first ++ more, read_exact (fun r m => (checked r m).1) layout, layout, ?_, checked⟩
  intro k r read
  obtain ⟨p, c, s⟩ := cover k r read
  exact ⟨fun a => List.mem_append_left _ (p a), fun a => List.mem_append_left _ (c a),
    fun a b => List.mem_append_left _ (s a b)⟩

theorem report_faults {l : GraphLayout} {notes : List String} (cover : NotesCover l notes)
    {records : List GateRecord} (valid : ∀ record ∈ records, record.validFor l)
    {i : UInt64} {payload : List UInt64} (seen : GateRecord.fault i payload ∈ records) :
    ∃ fault, readFault notes payload.toArray = some (fault, payload.length) ∧
      FaultSource l notes fault := by
  simpa using fault_read cover (valid _ seen).2

end Vesper.ForgeCorrespondence

namespace Vesper.ForgeCorrespondence
open TableEquations
open ForgeHost

-- The fragment supplies a token position for every operation. Registry
-- versions are the projections of the entries in dictionary order.
structure Metadata (h : HostGate α β ε μ π) where
  tokens : List Nat
  aligned : tokens.length = h.operations.length
  macroVersion : μ → UInt64
  callerVersion : π → UInt64

inductive HostDenial (μ π : Type) where
  | macroPolicy (macroDef : μ) (version : UInt64)
  | callerCeiling (caller : π) (version : UInt64)

inductive HostViolation (α ε μ π : Type) where
  | missingPolicy (e : ε) (macroDef : μ)
  | missingCeiling (caller : π)
  | graph (token : Nat) (e : ε) (kind : HostKind) (fault : HostFault)
  | exceeds (token : Nat) (e : ε) (kind : HostKind) (a : α)
      (trail : List HostPosition) (denied : List (HostDenial μ π))

structure HostStamp (ε μ π : Type) where
  expansion : ε
  macroDef : μ
  macroVersion : UInt64
  caller : π
  callerVersion : UInt64

structure HostAudit (α ε : Type) where
  token : Nat
  kind : HostKind
  origins : List ε
  requirements : List α

inductive HostEvent (α ε μ π : Type) where
  | violations (errors : List (HostViolation α ε μ π))
  | stamp (record : HostStamp ε μ π)
  | operation (audit : HostAudit α ε)
  | source (kind : HostKind)

variable {α β ε μ π : Type} {h : HostGate α β ε μ π}

def resolveDenial (registry : Metadata h) (pair : UInt64 × UInt64) : Option (HostDenial μ π) := do
  if pair.1 = DENIAL_MACRO_EMITS then
    let key ← h.macros.keys[pair.2.toNat]?
    return .macroPolicy key (registry.macroVersion key)
  let key ← h.ceilings.keys[pair.2.toNat]?
  return .callerCeiling key (registry.callerVersion key)

def resolvePath : List UInt64 → Option (List HostPosition)
  | [] => some []
  | pkg :: item :: rest => do
    let tail ← resolvePath rest
    pure ((pkg.toUInt32, item.toUInt32) :: tail)
  | [_] => none

def resolveRecord (registry : Metadata h) (notes : List String) :
    GateRecord → Option (HostEvent α ε μ π)
  | .missingPolicy id => do
    let e ← h.ids.keys[id.toNat]?
    pure (.violations [.missingPolicy e (h.expansion e).macroDef])
  | .missingCeiling id => do
    let e ← h.ids.keys[id.toNat]?
    pure (.violations [.missingCeiling (h.expansion e).caller])
  | .stamp id => do
    let e ← h.ids.keys[id.toNat]?
    let r := h.expansion e
    pure (.stamp ⟨e, r.macroDef, registry.macroVersion r.macroDef, r.caller, registry.callerVersion r.caller⟩)
  | .source i => do
    let op ← h.operations[i.toNat]?
    pure (.source op.kind)
  | .fault i payload => do
    let op ← h.operations[i.toNat]?
    let token ← registry.tokens[i.toNat]?
    let (fault, _) ← readFault notes payload.toArray
    pure (.violations (op.generated.map (fun e => .graph token e op.kind fault)))
  | .exceeds i j key _ trail pairs => do
    let op ← h.operations[i.toNat]?
    let token ← registry.tokens[i.toNat]?
    let e ← op.generated[j.toNat]?
    let auth ← h.numbering.auths.keys[key.toNat]?
    let steps ← resolvePath trail
    let denied ← pairs.mapM (resolveDenial registry)
    pure (.violations [.exceeds token e op.kind auth steps denied])
  | .audit i keys => do
    let op ← h.operations[i.toNat]?
    let token ← registry.tokens[i.toNat]?
    let requirements ← keys.mapM (fun key => h.numbering.auths.keys[key.toNat]?)
    pure (.operation ⟨token, op.kind, op.generated, requirements⟩)

theorem resolve_path (words : List UInt64) (count : Nat)
    (length : words.length = count * PATH_STEP_WORDS) : ∃ path, resolvePath words = some path := by
  induction count generalizing words with
  | zero =>
    simp at length
    exact ⟨[], by rw [length]; rfl⟩
  | succ n ih =>
    unfold PATH_STEP_WORDS at length
    cases words with
    | nil => simp at length
    | cons pkg rest =>
      cases rest with
      | nil => simp at length; omega
      | cons item rest =>
        obtain ⟨tail, read⟩ := ih rest (by
          simp only [List.length_cons] at length
          unfold PATH_STEP_WORDS
          omega)
        simp [resolvePath, read]

theorem resolve_list {σ τ : Type} (xs : List σ) (f : σ → Option τ)
    (all : ∀ x ∈ xs, ∃ y, f x = some y) : ∃ ys, xs.mapM f = some ys := by
  induction xs with
  | nil => exact ⟨[], rfl⟩
  | cons x rest ih =>
    obtain ⟨y, first⟩ := all x (by simp)
    obtain ⟨ys, tail⟩ := ih (fun z member => all z (by simp [member]))
    exact ⟨y :: ys, by simp [List.mapM_cons, first, tail]⟩

theorem resolve_denial (registry : Metadata h) {pair : UInt64 × UInt64}
    (valid : DenialIndex h.rows pair) : ∃ d, resolveDenial registry pair = some d := by
  unfold DenialIndex at valid
  split at valid
  · rename_i eq
    have known : pair.2.toNat < h.macros.keys.length := by simpa [HostGate.rows] using valid
    simp [resolveDenial, eq, known]
  · rename_i ne
    have known : pair.2.toNat < h.ceilings.keys.length := by simpa [HostGate.rows] using valid
    simp [resolveDenial, ne, known]

theorem resolve_record (registry : Metadata h) {l : GraphLayout} {notes : List String}
    (cover : NotesCover l notes) {r : GateRecord}
    (valid : r.validFor l) (indexed : r.indexedBy h.rows) :
    ∃ event, resolveRecord registry notes r = some event := by
  have expansion : ∀ i : UInt64, i.toNat < h.rows.expansions.length → i.toNat < h.ids.keys.length := by
    simp [HostGate.rows]
  have operation : ∀ i : UInt64, i.toNat < h.rows.ops.length →
      i.toNat < h.operations.length ∧ i.toNat < registry.tokens.length := by
    simp [HostGate.rows, registry.aligned]
  have key : ∀ i : UInt64, i.toNat < h.rows.effects.length → i.toNat < h.numbering.auths.keys.length := by
    simp [HostGate.rows, Numbering.authEffects]
  cases r with
  | missingPolicy i | missingCeiling i | stamp i =>
    simp [resolveRecord, expansion i indexed]
  | source i => simp [resolveRecord, (operation i indexed).1]
  | fault i payload =>
    obtain ⟨_, read, _⟩ := fault_read cover valid.2
    obtain ⟨op, token⟩ := operation i indexed
    simp [resolveRecord, op, token, read]
  | audit i keys =>
    obtain ⟨op, token⟩ := operation i indexed.1
    obtain ⟨_, read⟩ := resolve_list keys (fun a => h.numbering.auths.keys[a.toNat]?)
      (fun a member => ⟨_, List.getElem?_eq_getElem (key a (indexed.2 a member))⟩)
    simp [resolveRecord, op, token, read]
  | exceeds i j a steps trail pairs =>
    obtain ⟨⟨payload, atRow, pos⟩, atKey, denied⟩ := indexed
    obtain ⟨op, token⟩ := operation i (List.getElem?_eq_some_iff.mp atRow).choose
    have same : (h.operations[i.toNat]).payload h.ids = payload := by
      simpa [HostGate.rows, op] using atRow
    rw [← same, projected_origins, List.length_map] at pos
    obtain ⟨_, path⟩ := resolve_path trail steps.toNat valid.1
    obtain ⟨_, read⟩ := resolve_list pairs (resolveDenial registry)
      (fun pair member => resolve_denial registry (denied pair member))
    simp [resolveRecord, op, token, pos, key a atKey, path, read]

def resolveGate (registry : Metadata h) (notes : List String) (out : Words) := do
  let records ← readGate out.size out.toList
  records.mapM (resolveRecord registry notes)

theorem host_events (registry : Metadata h) (g : HostGraph α) (limits : HostLimits g)
    (same : h.numbering.auths = g.auths) (fits : h.rows.words.size < 2^64)
    (z : GateStops) (idx : IndexStops) (stops : WalkStops) (n : Nat)
    (capacity : GraphCapacity (g.layout limits) n)
    (valid : ∀ op ∈ h.operations, ∀ e ∈ op.generated, InvocationPath h (some e) (e :: h.ancestors e))
    (notes : List String) (cover : NotesCover (g.layout limits) notes) :
    let l := g.layout limits
    let graph := searchCalls l stops n
    let out := runGate z graph l.words h.rows.words
    Sufficient (fun f => «fg_gate$fuel» f l.words h.rows.words) out ∧
      ∃ records events, readGate out.size out.toList = some records ∧
        out.toList = records.flatMap GateRecord.pack ∧
        records.mapM (resolveRecord registry notes) = some events ∧
        resolveGate registry notes out = some events ∧ StampEffects h.rows.expansions 0 records := by
  obtain ⟨ready, records, read, packed, stamps, well⟩ := host_report h g limits same fits z idx stops n capacity valid
  obtain ⟨events, resolved⟩ := resolve_list records (resolveRecord registry notes)
    (fun record member => resolve_record registry cover (well record member).1 (well record member).2)
  exact ⟨ready, records, events, read, packed, resolved, by simp [resolveGate, read, resolved], stamps⟩
-- The public collections expose increasing key order. Repeated insertions
-- at one key leave the last value. A set is the identity-key case.
structure KeyOrder (κ : Type) where
  eq : DecidableEq κ
  le : κ → κ → Bool
  trans : ∀ a b c, le a b → le b c → le a c
  total : ∀ a b, le a b || le b a
  antisymm : ∀ a b, le a b → le b a → a = b

variable {κ σ : Type}

def lastValues (order : KeyOrder κ) (key : σ → κ) : List σ → List σ
  | [] => []
  | x :: xs =>
    let _ := order.eq
    if key x ∈ xs.map key then lastValues order key xs else x :: lastValues order key xs

def inOrder (order : KeyOrder κ) (key : σ → κ) (xs : List σ) :=
  (lastValues order key xs).mergeSort fun a b => order.le (key a) (key b)

def FinalValue (key : σ → κ) (xs : List σ) (x : σ) :=
  ∃ before after, xs = before ++ x :: after ∧ key x ∉ after.map key

theorem last_values (order : KeyOrder κ) (key : σ → κ) (xs : List σ) (x : σ) :
    x ∈ lastValues order key xs ↔ FinalValue key xs x := by
  induction xs with
  | nil => simp [lastValues, FinalValue]
  | cons first rest ih =>
    have splitLast : FinalValue key (first :: rest) x ↔
        (x = first ∧ key first ∉ rest.map key) ∨ FinalValue key rest x := by
      constructor
      · rintro ⟨before, after, eq, fresh⟩
        cases before with
        | nil =>
          simp at eq
          obtain ⟨rfl, rfl⟩ := eq
          exact .inl ⟨rfl, fresh⟩
        | cons head tail =>
          simp at eq
          exact .inr ⟨tail, after, eq.2, fresh⟩
      · rintro (⟨rfl, fresh⟩ | ⟨before, after, eq, fresh⟩)
        · exact ⟨[], rest, rfl, fresh⟩
        · exact ⟨first :: before, after, by simp [eq], fresh⟩
    rw [splitLast, lastValues]
    split <;> simp [*]

theorem collection_keys (order : KeyOrder κ) (key : σ → κ) (xs : List σ) :
    ((inOrder order key xs).map key).Nodup ∧
      (inOrder order key xs).Pairwise (fun a b => order.le (key a) (key b) = true) ∧
      ∀ x, x ∈ inOrder order key xs ↔ FinalValue key xs x := by
  have unique : ((lastValues order key xs).map key).Nodup := by
    induction xs with
    | nil => simp [lastValues]
    | cons first rest ih =>
      rw [lastValues]
      split
      · exact ih
      · rename_i fresh
        rw [List.map_cons, List.nodup_cons]
        refine ⟨?_, ih⟩
        intro duplicate
        obtain ⟨x, member, same⟩ := List.mem_map.mp duplicate
        obtain ⟨before, after, eq, _⟩ := (last_values order key rest x).mp member
        exact fresh (List.mem_map.mpr ⟨x, by simp [eq], same⟩)
  exact ⟨((List.mergeSort_perm _ _).map key).nodup_iff.mpr unique,
    List.pairwise_mergeSort (fun a b c => order.trans (key a) (key b) (key c))
      (fun a b => order.total (key a) (key b)) _,
    fun x => List.mem_mergeSort.trans (last_values order key xs x)⟩

theorem collection_set (order : KeyOrder κ) (xs : List κ) (x : κ) :
    x ∈ inOrder order id xs ↔ x ∈ xs := by
  unfold inOrder
  rw [List.mem_mergeSort]
  induction xs with
  | nil => simp [lastValues]
  | cons first rest ih =>
    rw [lastValues]
    split
    · rename_i seen
      simp at seen
      rw [ih, List.mem_cons]
      exact ⟨Or.inr, fun h => h.elim (fun eq => eq.symm ▸ seen) id⟩
    · simp [ih]

def HostEvent.errors : HostEvent α ε μ π → List (HostViolation α ε μ π)
  | .violations xs => xs
  | _ => []

def HostEvent.policy : HostEvent α ε μ π → Option (HostStamp ε μ π)
  | .stamp s => some s
  | _ => none

def HostEvent.audit : HostEvent α ε μ π → Option (HostAudit α ε)
  | .operation a => some a
  | _ => none

def HostEvent.sourceOp : HostEvent α ε μ π → Option HostKind
  | .source kind => some kind
  | _ => none

inductive GateDecision (α ε μ π : Type) where
  | rejected (errors : List (HostViolation α ε μ π))
  | accepted (policies : List (HostStamp ε μ π)) (audits : List (HostAudit α ε)) (source : List HostKind)

def collectEvents (errors : KeyOrder (HostViolation α ε μ π)) (ids : KeyOrder ε)
    (events : List (HostEvent α ε μ π)) : GateDecision α ε μ π :=
  let violations := inOrder errors id (events.flatMap HostEvent.errors)
  if violations.isEmpty then
    .accepted (inOrder ids HostStamp.expansion (events.filterMap HostEvent.policy))
      (events.filterMap HostEvent.audit) (events.filterMap HostEvent.sourceOp)
  else .rejected violations

def DecisionCorrect (errors : KeyOrder (HostViolation α ε μ π)) (ids : KeyOrder ε)
    (events : List (HostEvent α ε μ π)) : GateDecision α ε μ π → Prop
  | .rejected violations => violations ≠ [] ∧ violations.Nodup ∧
      violations.Pairwise (fun a b => errors.le a b = true) ∧
      ∀ v, v ∈ violations ↔ ∃ event ∈ events, v ∈ event.errors
  | .accepted policies audits source =>
      (∀ event ∈ events, event.errors = []) ∧
      (policies.map HostStamp.expansion).Nodup ∧
      policies.Pairwise (fun a b => ids.le a.expansion b.expansion = true) ∧
      (∀ stamp, stamp ∈ policies ↔ FinalValue HostStamp.expansion
        (events.filterMap HostEvent.policy) stamp) ∧
      audits = events.filterMap HostEvent.audit ∧ source = events.filterMap HostEvent.sourceOp

theorem collected_events (errors : KeyOrder (HostViolation α ε μ π)) (ids : KeyOrder ε)
    (events : List (HostEvent α ε μ π)) :
    DecisionCorrect errors ids events (collectEvents errors ids events) := by
  let raw := events.flatMap HostEvent.errors
  obtain ⟨unique, ordered, _⟩ := collection_keys errors id raw
  simp only [collectEvents]
  split
  · rename_i empty
    obtain ⟨distinct, sorted, latest⟩ := collection_keys ids HostStamp.expansion
      (events.filterMap HostEvent.policy)
    refine ⟨?_, distinct, sorted, latest, rfl, rfl⟩
    intro event member
    apply List.eq_nil_iff_forall_not_mem.mpr
    intro v seen
    have included := (collection_set errors raw v).mpr (List.mem_flatMap.mpr ⟨event, member, seen⟩)
    have absent : inOrder errors id raw = [] := List.isEmpty_iff.mp empty
    rw [absent] at included
    simp at included
  · rename_i nonempty
    exact ⟨fun eq => nonempty (List.isEmpty_iff.mpr eq), by simpa using unique, ordered,
      fun v => (collection_set errors raw v).trans List.mem_flatMap⟩

def decodeGate (registry : Metadata h) (notes : List String) (errors : KeyOrder (HostViolation α ε μ π))
    (ids : KeyOrder ε) (out : Words) :=
  (resolveGate registry notes out).map (collectEvents errors ids)

theorem resolved_member {A B : Type} {f : A → Option B} {xs : List A} {ys : List B}
    (resolved : xs.mapM f = some ys) {x : A} {y : B} (member : x ∈ xs) (entry : f x = some y) : y ∈ ys := by
  induction xs generalizing ys with
  | nil => simp at member
  | cons head rest ih =>
    rw [List.mapM_cons] at resolved
    cases first : f head with
    | none => simp [first] at resolved
    | some v =>
      cases later : rest.mapM f with
      | none => simp [first, later] at resolved
      | some tail =>
        simp [first, later] at resolved
        subst ys
        rcases List.mem_cons.mp member with rfl | next
        · rw [entry] at first
          simp [Option.some.inj first]
        · exact List.mem_cons_of_mem _ (ih later next)

inductive MissingDeclaration (h : HostGate α β ε μ π) : HostViolation α ε μ π → Prop where
  | policy {e : ε} (known : e ∈ h.ids.keys) (missing : (h.expansion e).macroDef ∉ h.macros.keys) :
      MissingDeclaration h (.missingPolicy e (h.expansion e).macroDef)
  | ceiling {e : ε} (known : e ∈ h.ids.keys) (missing : (h.expansion e).caller ∉ h.ceilings.keys) :
      MissingDeclaration h (.missingCeiling (h.expansion e).caller)

theorem absence_event {registry : Metadata h} {notes : List String} {records : List GateRecord}
    {events : List (HostEvent α ε μ π)} (stamps : StampEffects h.rows.expansions 0 records)
    (resolved : records.mapM (resolveRecord registry notes) = some events)
    {v : HostViolation α ε μ π} (missing : MissingDeclaration h v) :
    HostEvent.violations [v] ∈ events := by
  cases missing with
  | @policy e known absent =>
    have read := (origin_read h known).1
    have field : (h.row e).policy = absentRow := (search_absent _ _).mpr absent
    have member := (stamps _ _ read).1 field
    simp at member
    exact resolved_member resolved member (by simp [resolveRecord, (search_hit _ _ known).2])
  | @ceiling e known absent =>
    have read := (origin_read h known).1
    have field : (h.row e).ceiling = absentRow := (search_absent _ _).mpr absent
    have member := (stamps _ _ read).2.1 field
    simp at member
    exact resolved_member resolved member (by simp [resolveRecord, (search_hit _ _ known).2])

theorem absence_rejected {errors : KeyOrder (HostViolation α ε μ π)} {ids : KeyOrder ε}
    {events : List (HostEvent α ε μ π)} {decision : GateDecision α ε μ π}
    (correct : DecisionCorrect errors ids events decision) {v : HostViolation α ε μ π}
    (member : HostEvent.violations [v] ∈ events) :
    ∃ violations, decision = .rejected violations ∧ v ∈ violations := by
  cases decision with
  | accepted =>
    have empty := correct.1 _ member
    simp [HostEvent.errors] at empty
  | rejected violations =>
    exact ⟨violations, rfl, (correct.2.2.2 v).mpr ⟨_, member, by simp [HostEvent.errors]⟩⟩

theorem decoded_gate (registry : Metadata h) (g : HostGraph α) (limits : HostLimits g)
    (same : h.numbering.auths = g.auths) (fits : h.rows.words.size < 2^64)
    (z : GateStops) (idx : IndexStops) (stops : WalkStops) (n : Nat)
    (capacity : GraphCapacity (g.layout limits) n)
    (valid : ∀ op ∈ h.operations, ∀ e ∈ op.generated, InvocationPath h (some e) (e :: h.ancestors e))
    (notes : List String) (cover : NotesCover (g.layout limits) notes)
    (errors : KeyOrder (HostViolation α ε μ π)) (ids : KeyOrder ε) :
    let l := g.layout limits
    let graph := searchCalls l stops n
    let out := runGate z graph l.words h.rows.words
    Sufficient (fun f => «fg_gate$fuel» f l.words h.rows.words) out ∧
      ∃ events decision, resolveGate registry notes out = some events ∧
        decodeGate registry notes errors ids out = some decision ∧ DecisionCorrect errors ids events decision ∧
        ∀ v, MissingDeclaration h v → ∃ violations, decision = .rejected violations ∧ v ∈ violations := by
  obtain ⟨ready, _, events, _, _, mapped, resolved, stamps⟩ :=
    host_events registry g limits same fits z idx stops n capacity valid notes cover
  have correct := collected_events errors ids events
  refine ⟨ready, events, _, resolved, by rw [decodeGate, resolved]; rfl, correct, ?_⟩
  exact fun _ absent => absence_rejected correct (absence_event stamps mapped absent)

end Vesper.ForgeCorrespondence

namespace Vesper.ForgeCorrespondence
open TableEquations
open ForgeHost

variable {α β ε μ π : Type} {h : HostGate α β ε μ π}

theorem resolved_preimage {A B : Type} {f : A → Option B} {xs : List A} {ys : List B}
    (resolved : xs.mapM f = some ys) {y : B} (member : y ∈ ys) : ∃ x ∈ xs, f x = some y := by
  induction xs generalizing ys with
  | nil => simp at resolved; subst ys; simp at member
  | cons head rest ih =>
    rw [List.mapM_cons] at resolved
    cases first : f head with
    | none => simp [first] at resolved
    | some v =>
      cases later : rest.mapM f with
      | none => simp [first, later] at resolved
      | some tail =>
        simp [first, later] at resolved
        subst ys
        rcases List.mem_cons.mp member with rfl | next
        · exact ⟨_, by simp, first⟩
        · obtain ⟨x, found, read⟩ := ih later next
          exact ⟨x, by simp [found], read⟩

def Metadata.stampFor (registry : Metadata h) (e : ε) : HostStamp ε μ π :=
  let r := h.expansion e
  ⟨e, r.macroDef, registry.macroVersion r.macroDef, r.caller, registry.callerVersion r.caller⟩

theorem stamp_source {registry : Metadata h} {notes : List String} {record : GateRecord}
    {s : HostStamp ε μ π} (read : resolveRecord registry notes record = some (.stamp s)) :
    s.expansion ∈ h.ids.keys ∧ s = registry.stampFor s.expansion := by
  cases record <;> simp [resolveRecord, Option.bind_eq_some_iff] at read
  obtain ⟨e, found, rfl⟩ := read
  exact ⟨List.mem_iff_getElem?.mpr ⟨_, found⟩, rfl⟩

theorem final_key {κ σ : Type} {key : σ → κ} {xs : List σ} {k : κ}
    (seen : k ∈ xs.map key) : ∃ x, FinalValue key xs x ∧ key x = k := by
  induction xs with
  | nil => simp at seen
  | cons first rest ih =>
    by_cases later : k ∈ rest.map key
    · obtain ⟨x, ⟨before, after, rfl, final⟩, chosen⟩ := ih later
      exact ⟨x, ⟨first :: before, after, rfl, final⟩, chosen⟩
    · have firstKey : k = key first := (List.mem_cons.mp seen).resolve_right later
      subst k
      exact ⟨first, ⟨[], rest, rfl, later⟩, rfl⟩

theorem accepted_stamps {registry : Metadata h} {notes : List String} {records : List GateRecord}
    {events : List (HostEvent α ε μ π)} (stamps : StampEffects h.rows.expansions 0 records)
    (resolved : records.mapM (resolveRecord registry notes) = some events)
    {errors : KeyOrder (HostViolation α ε μ π)} {ids : KeyOrder ε}
    {policies : List (HostStamp ε μ π)} {audits : List (HostAudit α ε)} {source : List HostKind}
    (accepted : DecisionCorrect errors ids events (.accepted policies audits source)) :
    ∀ s, s ∈ policies ↔ s.expansion ∈ h.ids.keys ∧ s = registry.stampFor s.expansion := by
  have noMissing {v} (absent : MissingDeclaration h v) : False := by
    have denied := accepted.1 _ (absence_event stamps resolved absent)
    simp [HostEvent.errors] at denied
  have stamped {s : HostStamp ε μ π} (present : s ∈ policies) :
      s.expansion ∈ h.ids.keys ∧ s = registry.stampFor s.expansion := by
    obtain ⟨before, after, eq, _⟩ := (accepted.2.2.2.1 s).mp present
    have member : s ∈ events.filterMap HostEvent.policy := by simp [eq]
    obtain ⟨event, seen, value⟩ := List.mem_filterMap.mp member
    cases event <;> simp [HostEvent.policy] at value
    subst s
    obtain ⟨_, _, read⟩ := resolved_preimage resolved seen
    exact stamp_source read
  intro s
  refine ⟨stamped, ?_⟩
  rintro ⟨known, correct⟩
  have policy : (h.row s.expansion).policy ≠ absentRow := by
    intro eq
    exact noMissing (.policy known ((search_absent _ _).mp eq))
  have ceiling : (h.row s.expansion).ceiling ≠ absentRow := by
    intro eq
    exact noMissing (.ceiling known ((search_absent _ _).mp eq))
  have emitted := (stamps _ _ (origin_read h known).1).2.2 policy ceiling
  simp at emitted
  have event : HostEvent.stamp s ∈ events := by
    apply resolved_member resolved emitted
    simp [resolveRecord, (search_hit _ _ known).2]
    exact correct.symm
  have key : s.expansion ∈ (events.filterMap HostEvent.policy).map HostStamp.expansion :=
    List.mem_map_of_mem (List.mem_filterMap.mpr ⟨_, event, rfl⟩)
  obtain ⟨chosen, latest, same⟩ := final_key key
  have present := (accepted.2.2.2.1 chosen).mpr latest
  have eq : chosen = s := (stamped present).2.trans (by rw [same]; exact correct.symm)
  exact eq ▸ present

structure HostReceipt (α ε μ π φ : Type) where
  schema : UInt32
  session : UInt64
  version : String
  policies : List (HostStamp ε μ π)
  audits : List (HostAudit α ε)
  source : List HostKind
  fragment : φ

variable {φ : Type}

def finishGate (session : UInt64) (version : String) (fragment : φ) :
    GateDecision α ε μ π → Except (List (HostViolation α ε μ π)) (HostReceipt α ε μ π φ)
  | .rejected errors => .error errors
  | .accepted policies audits source =>
    .ok ⟨AUTHORITY_SCHEMA_VERSION, session, version, policies, audits, source, fragment⟩

def ResultCorrect (registry : Metadata h) (session : UInt64) (version : String) (fragment : φ)
    (errors : KeyOrder (HostViolation α ε μ π)) (ids : KeyOrder ε) (events : List (HostEvent α ε μ π)) :
    Except (List (HostViolation α ε μ π)) (HostReceipt α ε μ π φ) → Prop
  | .error violations => DecisionCorrect errors ids events (.rejected violations) ∧
      ∀ v, MissingDeclaration h v → v ∈ violations
  | .ok value =>
      value.schema = AUTHORITY_SCHEMA_VERSION ∧ value.session = session ∧
      value.version = version ∧ value.fragment = fragment ∧
      DecisionCorrect errors ids events (.accepted value.policies value.audits value.source) ∧
      ∀ s, s ∈ value.policies ↔ s.expansion ∈ h.ids.keys ∧ s = registry.stampFor s.expansion

theorem host_result (registry : Metadata h) (session : UInt64) (version : String)
    (fragment : φ) (g : HostGraph α) (limits : HostLimits g)
    (same : h.numbering.auths = g.auths) (fits : h.rows.words.size < 2^64)
    (z : GateStops) (idx : IndexStops) (stops : WalkStops) (n : Nat)
    (capacity : GraphCapacity (g.layout limits) n)
    (valid : ∀ op ∈ h.operations, ∀ e ∈ op.generated, InvocationPath h (some e) (e :: h.ancestors e))
    (notes : List String) (cover : NotesCover (g.layout limits) notes)
    (errors : KeyOrder (HostViolation α ε μ π)) (ids : KeyOrder ε) :
    let l := g.layout limits
    let graph := searchCalls l stops n
    let out := runGate z graph l.words h.rows.words
    Sufficient (fun f => «fg_gate$fuel» f l.words h.rows.words) out ∧
      ∃ events result, resolveGate registry notes out = some events ∧
        (decodeGate registry notes errors ids out).map (finishGate session version fragment) = some result ∧
        ResultCorrect registry session version fragment errors ids events result := by
  obtain ⟨ready, _, events, _, _, mapped, resolved, stamps⟩ :=
    host_events registry g limits same fits z idx stops n capacity valid notes cover
  have correct := collected_events errors ids events
  refine ⟨ready, events, finishGate session version fragment (collectEvents errors ids events),
    resolved, by rw [decodeGate, resolved]; rfl, ?_⟩
  cases decision : collectEvents errors ids events with
  | rejected violations =>
    rw [decision] at correct
    refine ⟨correct, ?_⟩
    intro v absent
    exact (correct.2.2.2 v).mpr ⟨_, absence_event stamps mapped absent, by simp [HostEvent.errors]⟩
  | accepted policies audits source =>
    rw [decision] at correct
    exact ⟨rfl, rfl, rfl, rfl, correct, accepted_stamps stamps mapped correct⟩

end Vesper.ForgeCorrespondence

namespace Vesper.ForgeCorrespondence
open ForgeHost

def mintId (next limit : UInt32) : Option UInt32 :=
  let result := fg_counter_mint next.toUInt64 limit.toUInt64
  if result ≥ UInt32.size.toUInt64 then none else some result.toUInt32

theorem emitted_mint (next limit : UInt32) :
    mintId next limit = if next < limit then some next else none := by
  simp [mintId, fg_counter_mint, counter_mint, Id.run, pure, «$block_counter_mint_1»,
    UInt32.lt_iff_toNat_lt, UInt64.le_iff_toNat_le]
  have bounded := UInt32.toNat_lt next
  simp [UInt32.size]
  split <;> simp_all

theorem minted_next {next limit index : UInt32} (ok : mintId next limit = some index) :
    index = next ∧ (index + 1).toNat = next.toNat + 1 ∧ (index + 1) ≤ limit := by
  rw [emitted_mint] at ok
  split at ok
  · obtain rfl := Option.some.inj ok
    rename_i smaller
    have lt := UInt32.lt_iff_toNat_lt.mp smaller
    have room := UInt32.toNat_lt limit
    rw [UInt32.le_iff_toNat_le, UInt32.toNat_add, UInt32.toNat_one, Nat.mod_eq_of_lt (by omega)]
    exact ⟨rfl, rfl, lt⟩
  · contradiction

structure ExpansionId where
  session : UInt64
  index : UInt32
  deriving DecidableEq

def missingStatus : UInt64 := 0

def beginStatus (prior : List ExpansionId) (status : UInt32 → UInt64) (index : UInt32) :=
  if index ∈ prior.map ExpansionId.index then status index else missingStatus

def beginCode (session : UInt64) (prior : List ExpansionId) (status : UInt32 → UInt64)
    (known isMacro packageKnown : Bool) (site : Option ExpansionId) :=
  match site with
  | none => fg_host_check_begin_expansion known isMacro false packageKnown 0 session 0
  | some parent => fg_host_check_begin_expansion known isMacro true false parent.session session
      (beginStatus prior status parent.index)

theorem prior_parent {session : UInt64} {prior : List ExpansionId} {status : UInt32 → UInt64}
    {known isMacro packageKnown : Bool} {p : ExpansionId}
    (ordered : ∀ e ∈ prior, e.session = session)
    (success : beginCode session prior status known isMacro packageKnown (some p) = 0) :
    p ∈ prior ∧ p.session = session ∧ status p.index = finishedStatus := by
  rw [beginCode, emitted_begin] at success
  obtain ⟨_, _, same, finished⟩ := success
  rw [beginStatus] at finished
  split at finished
  · rename_i member
    obtain ⟨e, present, index⟩ := List.mem_map.mp member
    have eq : p = e := by
      have current := ordered e present
      cases p; cases e
      simp_all
    exact ⟨eq.symm ▸ present, same, finished⟩
  · contradiction

variable {α β μ π : Type}

-- Successful allocations advance even if an error before insertion
-- leaves a gap. Failed allocations and status changes consume no ID.
inductive CreationLog (session : UInt64) (limit : UInt32)
    (read : ExpansionId → HostExpansion ExpansionId μ π) : UInt32 → List ExpansionId → Prop where
  | start : CreationLog session limit read 0 []
  | unused {next prior index} (earlier : CreationLog session limit read next prior)
      (mint : mintId next limit = some index) :
      CreationLog session limit read (index + 1) prior
  | insert {next prior index status known isMacro packageKnown}
      (earlier : CreationLog session limit read next prior)
      (accepted : beginCode session prior status known isMacro packageKnown (read ⟨session, index⟩).parent = 0)
      (mint : mintId next limit = some index) :
      CreationLog session limit read (index + 1) (⟨session, index⟩ :: prior)

def Created (session : UInt64) (read : ExpansionId → HostExpansion ExpansionId μ π)
    (next : UInt32) (prior : List ExpansionId) : Prop :=
  ∀ e ∈ prior, e.session = session ∧ e.index.toNat < next.toNat ∧
    ∀ p, (read e).parent = some p → p ∈ prior ∧ p.index.toNat < e.index.toNat

theorem created_ids {session : UInt64} {limit next : UInt32} {prior : List ExpansionId}
    {read : ExpansionId → HostExpansion ExpansionId μ π} (history : CreationLog session limit read next prior) :
    Created session read next prior ∧ prior.Nodup := by
  induction history with
  | start => simp [Created]
  | unused _ mint ih =>
    obtain ⟨_, advanced, _⟩ := minted_next mint
    refine ⟨?_, ih.2⟩
    intro e member
    obtain ⟨same, earlier, parents⟩ := ih.1 e member
    exact ⟨same, by omega, parents⟩
  | @insert next prior index status known isMacro packageKnown _ accepted mint ih =>
    obtain ⟨rfl, advanced, _⟩ := minted_next mint
    have fresh : (⟨session, index⟩ : ExpansionId) ∉ prior := by
      intro used
      exact Nat.lt_irrefl index.toNat (ih.1 _ used).2.1
    refine ⟨?_, List.nodup_cons.mpr ⟨fresh, ih.2⟩⟩
    intro e member
    rcases List.mem_cons.mp member with rfl | earlier
    · refine ⟨rfl, ?_, ?_⟩
      · rw [advanced]
        exact Nat.lt_succ_self _
      · intro p site
        rw [site] at accepted
        have closed := (prior_parent (fun id present => (ih.1 id present).1) accepted).1
        exact ⟨List.mem_cons_of_mem _ closed, (ih.1 _ closed).2.1⟩
    · obtain ⟨same, bound, parents⟩ := ih.1 e earlier
      refine ⟨same, by omega, ?_⟩
      intro p site
      obtain ⟨present, lt⟩ := parents p site
      exact ⟨List.mem_cons_of_mem _ present, lt⟩

def followParents (read : ExpansionId → HostExpansion ExpansionId μ π) :
    Nat → Option ExpansionId → List ExpansionId
  | 0, _ | _, none => []
  | fuel + 1, some e => e :: followParents read fuel (read e).parent

def HostGate.reconstruct (h : HostGate α β ExpansionId μ π) : HostGate α β ExpansionId μ π :=
  {h with ancestors := fun e => followParents h.expansion e.index.toNat (h.expansion e).parent}

def ParentClosed (h : HostGate α β ExpansionId μ π) : Prop :=
  ∀ e ∈ h.ids.keys, ∀ p, (h.expansion e).parent = some p → p ∈ h.ids.keys

theorem follow_created {session : UInt64} {next : UInt32} {prior : List ExpansionId}
    {h : HostGate α β ExpansionId μ π} (made : Created session h.expansion next prior)
    (included : h.ids.keys ⊆ prior) (closed : ParentClosed h)
    (fuel : Nat) (e : ExpansionId) (known : e ∈ h.ids.keys) (room : e.index.toNat ≤ fuel) :
    InvocationPath h.reconstruct (some e) (e :: followParents h.expansion fuel (h.expansion e).parent) := by
  induction fuel generalizing e with
  | zero =>
    apply InvocationPath.expansion (h := h.reconstruct) known
    change InvocationPath h.reconstruct (h.expansion e).parent _
    cases site : (h.expansion e).parent with
    | none => exact .source
    | some p =>
      have smaller := ((made e (included known)).2.2 _ site).2
      omega
  | succ fuel ih =>
    apply InvocationPath.expansion (h := h.reconstruct) known
    change InvocationPath h.reconstruct (h.expansion e).parent _
    cases site : (h.expansion e).parent with
    | none => exact .source
    | some p =>
      have smaller := ((made e (included known)).2.2 _ site).2
      exact ih p (closed e known p site) (by omega)

-- BTreeMap membership and insertion projected to its keys. Order
-- is immaterial here. HostGate.ids separately captures numbering.
inductive Visit (read : ExpansionId → HostExpansion ExpansionId μ π) :
    ExpansionId → List ExpansionId → List ExpansionId → Prop where
  | cached {e keys} : e ∈ keys → Visit read e keys keys
  | source {e keys} : e ∉ keys → (read e).parent = none → Visit read e keys (e :: keys)
  | step {e keys p result} : e ∉ keys → (read e).parent = some p →
      Visit read p (e :: keys) result → Visit read e keys result

inductive Visits (read : ExpansionId → HostExpansion ExpansionId μ π) :
    List ExpansionId → List ExpansionId → List ExpansionId → Prop where
  | done {keys} : Visits read [] keys keys
  | more {e rest keys middle result} : Visit read e keys middle → Visits read rest middle result →
      Visits read (e :: rest) keys result

def collectParent (read : ExpansionId → HostExpansion ExpansionId μ π) :
    Nat → Option ExpansionId → List ExpansionId → List ExpansionId
  | _, none, keys | 0, _, keys => keys
  | fuel + 1, some e, keys =>
      if e ∈ keys then keys else collectParent read fuel (read e).parent (e :: keys)

def collectTokens (read : ExpansionId → HostExpansion ExpansionId μ π)
    (tokens : List ExpansionId) : List ExpansionId :=
  tokens.foldl (fun keys e => collectParent read (e.index.toNat + 1) (some e) keys) []

variable {session : UInt64} {next : UInt32} {prior : List ExpansionId}
    {read : ExpansionId → HostExpansion ExpansionId μ π}

theorem collect_parent (made : Created session read next prior) (fuel : Nat) {e : ExpansionId}
    (known : e ∈ prior) (room : e.index.toNat < fuel) {keys : List ExpansionId} (included : keys ⊆ prior) :
    let result := collectParent read fuel (some e) keys
    Visit read e keys result ∧ e ∈ result ∧ keys ⊆ result ∧ result ⊆ prior ∧
      ∀ x ∈ result, x ∈ keys ∨ ∀ p, (read x).parent = some p → p ∈ result := by
  induction fuel generalizing e keys with
  | zero => omega
  | succ fuel ih =>
    rw [collectParent]
    split
    · rename_i found
      exact ⟨.cached found, found, List.Subset.refl _, included, fun _ h => .inl h⟩
    rename_i newId
    have added : e :: keys ⊆ prior := List.cons_subset.mpr ⟨known, included⟩
    cases edge : (read e).parent with
    | none =>
      rw [collectParent]
      refine ⟨.source newId edge, by simp, List.subset_cons_of_subset _ (List.Subset.refl _), added, ?_⟩
      intro x seen
      rcases List.mem_cons.mp seen with rfl | old
      · exact Or.inr (by simp [edge])
      · exact .inl old
    | some p =>
      obtain ⟨found, earlier⟩ := (made e known).2.2 _ edge
      obtain ⟨trace, parent, prev, subset, closed⟩ := ih found (by omega) added
      refine ⟨.step newId edge trace, prev (by simp), fun _ h => prev (List.mem_cons_of_mem _ h), subset, ?_⟩
      intro x seen
      rcases closed x seen with entry | registered
      · rcases List.mem_cons.mp entry with rfl | old
        · exact Or.inr (by simpa [edge] using parent)
        · exact .inl old
      · exact .inr registered

def AllParents (read : ExpansionId → HostExpansion ExpansionId μ π) (keys : List ExpansionId) :=
  ∀ e ∈ keys, ∀ p, (read e).parent = some p → p ∈ keys

theorem collect_tokens (made : Created session read next prior) (tokens : List ExpansionId)
    (known : tokens ⊆ prior) :
    let result := collectTokens read tokens
    Visits read tokens [] result ∧ tokens ⊆ result ∧ result ⊆ prior ∧ AllParents read result := by
  have loop (xs keys : List ExpansionId) (seen : xs ⊆ prior) (included : keys ⊆ prior)
      (closed : AllParents read keys) :
      let result := xs.foldl (fun acc e => collectParent read (e.index.toNat + 1) (some e) acc) keys
      Visits read xs keys result ∧ xs ⊆ result ∧ keys ⊆ result ∧ result ⊆ prior ∧ AllParents read result := by
    induction xs generalizing keys with
    | nil => exact ⟨.done, by simp, List.Subset.refl _, included, closed⟩
    | cons e rest ih =>
      obtain ⟨head, tail⟩ := List.cons_subset.mp seen
      obtain ⟨visit, present, prev, subset, newKeys⟩ := collect_parent made _ head (Nat.lt_succ_self _) included
      obtain ⟨later, roots, keep, registered, complete⟩ := ih _ tail subset (by
        intro x member p edge
        rcases newKeys x member with old | entry
        · exact prev (closed _ old _ edge)
        · exact entry _ edge)
      exact ⟨.more visit later, List.cons_subset.mpr ⟨keep present, roots⟩, prev.trans keep, registered, complete⟩
  obtain ⟨visits, roots, _, registered, complete⟩ := loop tokens [] known (by simp) (by simp [AllParents])
  exact ⟨visits, roots, registered, complete⟩

variable {φ : Type} {h : HostGate α β ExpansionId μ π}

theorem visit_unique {e : ExpansionId} {keys first second : List ExpansionId}
    (left : Visit read e keys first) (right : Visit read e keys second) : first = second := by
  induction left generalizing second with
  | cached seen => cases right <;> first | rfl | contradiction
  | source fresh site => cases right <;> first | rfl | contradiction | simp_all
  | step fresh site _ ih =>
    cases right with
    | cached => contradiction
    | source => simp_all
    | step _ edge later =>
      rw [site] at edge
      obtain rfl := Option.some.inj edge
      exact ih later

theorem visits_unique {tokens keys first second : List ExpansionId}
    (left : Visits read tokens keys first) (right : Visits read tokens keys second) : first = second := by
  induction left with
  | done => cases right; rfl
  | more head _ ih =>
    cases right with
    | more first tail =>
      obtain rfl := visit_unique head first
      exact ih tail

structure ResolvedOrigins (h : HostGate α β ExpansionId μ π) (prior : List ExpansionId) : Prop where
  tokenRows : ∃ tokens keys, tokens ⊆ prior ∧ Visits h.expansion tokens [] keys ∧
    (∀ id, id ∈ keys ↔ id ∈ h.ids.keys) ∧ ∀ op ∈ h.operations, op.generated ⊆ tokens

theorem resolved_ancestry {session : UInt64} {limit next : UInt32} {prior : List ExpansionId}
    (history : CreationLog session limit h.expansion next prior) (resolved : ResolvedOrigins h prior) :
    ∀ op ∈ h.operations, ∀ e ∈ op.generated,
      InvocationPath h.reconstruct (some e) (e :: h.reconstruct.ancestors e) := by
  obtain ⟨tokens, keys, known, walk, numbered, generated⟩ := resolved.tokenRows
  have made := (created_ids history).1
  obtain ⟨full, roots, subset, parents⟩ := collect_tokens made tokens known
  obtain rfl := visits_unique full walk
  have included : h.ids.keys ⊆ prior := fun e seen => subset ((numbered e).mpr seen)
  have closed : ParentClosed h := fun e seen p edge =>
    (numbered p).mp (parents e ((numbered e).mpr seen) p edge)
  intro op member e present
  exact follow_created made included closed _ _ ((numbered e).mp (roots (generated op member present))) (Nat.le_refl _)

theorem resolved_result (registry : Metadata h) (session : UInt64) (version : String)
    (fragment : φ) (g : HostGraph α) (limits : HostLimits g)
    (same : h.numbering.auths = g.auths) (fits : h.rows.words.size < 2^64)
    (z : GateStops) (idx : IndexStops) (stops : WalkStops) (n : Nat)
    (capacity : GraphCapacity (g.layout limits) n)
    {limit next : UInt32} {prior : List ExpansionId} (history : CreationLog session limit h.expansion next prior)
    (resolved : ResolvedOrigins h prior)
    (notes : List String) (cover : NotesCover (g.layout limits) notes)
    (errors : KeyOrder (HostViolation α ExpansionId μ π)) (ids : KeyOrder ExpansionId) :
    let l := g.layout limits
    let graph := searchCalls l stops n
    let out := runGate z graph l.words h.rows.words
    Sufficient (fun f => «fg_gate$fuel» f l.words h.rows.words) out ∧
      ∃ events result, resolveGate registry notes out = some events ∧
        (decodeGate registry notes errors ids out).map (finishGate session version fragment) = some result ∧
        ResultCorrect registry session version fragment errors ids events result := by
  let registry' : Metadata h.reconstruct :=
    ⟨registry.tokens, registry.aligned, registry.macroVersion, registry.callerVersion⟩
  obtain ⟨ready, events, result, read, decoded, correct⟩ :=
    host_result registry' session version fragment g limits same fits z idx stops n capacity
      (resolved_ancestry (h := h) history resolved) notes cover errors ids
  refine ⟨ready, events, result, read, decoded, ?_⟩
  cases result with
  | ok => exact correct
  | error violations =>
    refine ⟨correct.1, ?_⟩
    intro v missing
    apply correct.2
    cases missing with
    | policy known absent => exact .policy known absent
    | ceiling known absent => exact .ceiling known absent

end Vesper.ForgeCorrespondence

namespace Vesper.ForgeCorrespondence
open TableEquations
variable {α β μ π φ : Type}

inductive TokenOrigin (π : Type) where
  | source (pkg : π)
  | expansion (e : ExpansionId)

def TokenOrigin.generated : TokenOrigin π → Option ExpansionId
  | .source _ => none
  | .expansion e => some e

-- The sorted vector after deduplication and the set's ordered iteration
-- have the same contract. The order covers complete origins before
-- projecting away source packages.
structure OrderedKeys {κ : Type} (order : KeyOrder κ) (input output : List κ) : Prop where
  unique : output.Nodup
  sorted : output.Pairwise (fun a b => order.le a b = true)
  retained : ∀ key, key ∈ output ↔ key ∈ input

theorem ordered_keys {κ : Type} {order : KeyOrder κ} {input output : List κ}
    (contract : OrderedKeys order input output) :
    output = inOrder order id input := by
  obtain ⟨unique, sorted, _⟩ := collection_keys order id input
  have same := List.perm_ext_iff_of_nodup contract.unique
    (by simpa using unique : (inOrder order id input).Nodup)
  exact List.Perm.eq_of_pairwise (fun a b _ _ => order.antisymm a b) contract.sorted sorted
    (same.mpr (fun key => (contract.retained key).trans (collection_set order input key).symm))

def readOrigins (table : List (TokenOrigin π)) (indices : List UInt64) :=
  indices.mapM (fun i => table[i.toUSize.toNat]?)

def decodeOrigins (order : KeyOrder (TokenOrigin π)) (tokens : List (TokenOrigin π))
    (indices : List UInt64) :=
  (readOrigins (inOrder order id tokens) indices).map (fun values =>
    (inOrder order id values).map TokenOrigin.generated)

structure OriginSlice (order : KeyOrder (TokenOrigin π)) (tokens : List (TokenOrigin π))
    (indices : List UInt64) (op : HostOperation ExpansionId) : Prop where
  decoded : ∃ table values origins,
    OrderedKeys order tokens table ∧ readOrigins table indices = some values ∧
    OrderedKeys order values origins ∧ op.origins = origins.map TokenOrigin.generated

theorem decoded_origins {order : KeyOrder (TokenOrigin π)} {tokens : List (TokenOrigin π)}
    {indices : List UInt64} {op : HostOperation ExpansionId} (slice : OriginSlice order tokens indices op) :
    decodeOrigins order tokens indices = some op.origins ∧
      ∀ e, e ∈ op.generated ↔ ∃ i ∈ indices, (inOrder order id tokens)[i.toUSize.toNat]? = some (.expansion e) := by
  obtain ⟨table, values, origins, indexed, read, set, projected⟩ := slice.decoded
  rw [ordered_keys indexed] at read
  refine ⟨?_, ?_⟩
  · rw [decodeOrigins, read, Option.map_some, projected, ordered_keys set]
  intro e
  rw [HostOperation.generated, projected]
  constructor
  · intro member
    obtain ⟨_, seen, equal⟩ := List.mem_filterMap.mp member
    obtain ⟨origin, found, rfl⟩ := List.mem_map.mp seen
    cases origin with
    | source => contradiction
    | expansion x =>
      obtain rfl := Option.some.inj equal
      exact resolved_preimage read ((set.retained _).mp found)
  · rintro ⟨i, atKey, entry⟩
    have mapped := resolved_member read atKey entry
    have found := (set.retained _).mpr mapped
    exact List.mem_filterMap.mpr ⟨_, List.mem_map_of_mem found, rfl⟩

theorem generated_origins {order : KeyOrder (TokenOrigin π)} {tokens : List (TokenOrigin π)}
    {indices : List UInt64} {op : HostOperation ExpansionId} (slice : OriginSlice order tokens indices op) :
    op.generated ⊆ tokens.filterMap TokenOrigin.generated := by
  obtain ⟨_, exactKeys⟩ := decoded_origins slice
  intro e member
  obtain ⟨i, _, entry⟩ := (exactKeys e).mp member
  have found := (collection_set order tokens _).mp (List.mem_iff_getElem?.mpr ⟨_, entry⟩)
  exact List.mem_filterMap.mpr ⟨_, found, rfl⟩

open ForgeHost

abbrev OriginResumeLoop := UInt64 → UInt64 → UInt64 → R → Unit × R

def originSteps (stop : OriginResumeLoop) : Nat → OriginResumeLoop
  | 0 => stop
  | k + 1 =>
    let step := «open_$block_push_op_2» («open_$block_push_op_4» (originSteps stop k))
    «open_$block_push_op_1» step «open_$block_push_op_3»

def originResult (r : R) (start : UInt64) (indices : List UInt64) :=
  ((), {r with out := r.out ++ indices.toArray, apool := r.apool.extract 0 start.toNat})

theorem origin_loop (stop : OriginResumeLoop) (indices : List UInt64)
    (i n start : UInt64) (r : R)
    (read : Segment r.apool (start + i).toNat indices) (room : i.toNat + indices.length = n.toNat) :
    originSteps stop (indices.length + 1) i n start r = originResult r start indices ∧
    Sufficient (fun f => «$block_push_op_1$fuel» f i n start r) (originResult r start indices) := by
  induction indices generalizing i r with
  | nil =>
    have last : ¬ i < n := by simp [UInt64.lt_iff_toNat_lt, ← room]
    simp only [originResult, Array.append_empty]
    constructor
    · rw [List.length_nil, originSteps]
      simp only [«open_$block_push_op_1», «open_$block_push_op_3», Id.run, pure,
        last, decide_false, Bool.false_eq_true, ↓reduceIte]
    · refine ⟨pushExit, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel enough]
      simp only [«$block_push_op_1$fuel», «$block_push_op_3$fuel», last, decide_false,
        Bool.false_eq_true, ↓reduceIte]
      rfl
  | cons x rest ih =>
    simp only [List.length_cons] at room
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have value : sq r.apool (start + i) = x := segment_head read
    let updated := {r with out := r.out.push x}
    obtain ⟨next, cost, fuel⟩ := ih (i + 1) updated
      (by rw [← UInt64.add_assoc]; exact (segment_tail read).1) (by rw [index_next more]; omega)
    have result : originResult r start (x :: rest) = originResult updated start rest := by
      simp only [originResult, updated, Array.push_eq_append, ← List.toArray_cons, Array.append_assoc]
    rw [result]
    constructor
    · rw [List.length_cons, originSteps]
      simp only [«open_$block_push_op_1», «open_$block_push_op_2», «open_$block_push_op_4»,
        Id.run, pure, more, decide_true, ↓reduceIte, value]
      exact next
    · refine ⟨cost + pushStride, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel (show pushStride ≤ f by omega)]
      simp only [«$block_push_op_1$fuel», «$block_push_op_2$fuel», «$block_push_op_4$fuel»,
        more, decide_true, ↓reduceIte, value]
      exact fuel _ (by omega)

structure ResolverRow where
  kind : UInt64
  a : UInt64
  b : UInt64
  c : UInt64
  d : UInt64
  token : UInt64
  indices : List UInt64

-- The resolver's third record class is the host's default match arm.
def operationTag : UInt64 := 3

def ResolverRow.words (row : ResolverRow) :=
  operationTag :: row.kind :: row.a :: row.b :: row.c :: row.d :: row.token ::
    row.indices.length.toUInt64 :: row.indices

def pushOperation (stop : OriginResumeLoop) (r : R) (kind a b c d token start : UInt64) :=
  open_push_op («open_$block_push_op_0» (originSteps stop (r.apool.size - start.toNat + 1)))
    r kind a b c d token start

theorem emitted_operation (stop : OriginResumeLoop) (r : R) (row : ResolverRow)
    (start : UInt64) (before : List UInt64) (atStart : before.length = start.toNat)
    (pool : r.apool.toList = before ++ row.indices) (fits : r.apool.size < 2^64) :
    let out := originResult r start row.words
    pushOperation stop r row.kind row.a row.b row.c row.d row.token start = out ∧
      Sufficient (fun f => «push_op$fuel» f r row.kind row.a row.b row.c row.d row.token start) out := by
  have size : r.apool.size = start.toNat + row.indices.length := by
    rw [← Array.length_toList, pool, List.length_append, atStart]
  have index : r.apool.size.toUInt64 - start = row.indices.length.toUInt64 := by
    have cast : r.apool.size.toUInt64.toNat = r.apool.size := Nat.mod_eq_of_lt fits
    rw [← UInt64.toNat_inj, UInt64.toNat_sub_of_le _ _ (UInt64.le_iff_toNat_le.mpr (by omega)),
      cast, show row.indices.length.toUInt64.toNat = row.indices.length from Nat.mod_eq_of_lt (by omega)]
    omega
  let head := (((((((r.out.push operationTag).push row.kind).push row.a).push row.b).push row.c).push row.d).push
    row.token).push row.indices.length.toUInt64
  let initial := {r with out := head}
  obtain ⟨run, cost, fuel⟩ := origin_loop stop row.indices 0 row.indices.length.toUInt64 start initial
    ⟨fits, before, [], by simpa [initial] using pool, by simpa using atStart⟩
    (by simpa using (Nat.mod_eq_of_lt (show row.indices.length < 2^64 by omega)).symm)
  have report : originResult r start row.words = originResult initial start row.indices := by
    have append : r.out ++ row.words.toArray = head ++ row.indices.toArray := by
      apply Array.toList_inj.mp
      simp [head, ResolverRow.words]
    simp only [originResult, initial, append]
  dsimp only
  rw [report]
  constructor
  · unfold pushOperation
    simp only [open_push_op, «open_$block_push_op_0», Id.run, pure, index,
      show r.apool.size - start.toNat = row.indices.length by omega]
    exact run
  · refine ⟨cost + pushEntry, ?_⟩
    intro f enough
    rw [← Nat.sub_add_cancel (show pushEntry ≤ f by omega)]
    simp only [«push_op$fuel», «$block_push_op_0$fuel», index]
    exact fuel _ (by omega)

def unpackDef (pkg item : UInt64) : DefinitionId :=
  ⟨pkg.toUInt32.toUInt64, item.toUInt32.toUInt64⟩

def ResolverRow.operation (row : ResolverRow) :=
  if row.kind = OP_USE then HostKind.use (unpackDef row.a row.b)
  else if row.kind = OP_HANDLER then
    HostKind.handler (unpackDef row.a row.b) (unpackDef row.c row.d)
  else HostKind.indirect

def readOperation (order : KeyOrder (TokenOrigin π)) (tokens : List (TokenOrigin π)) (words : List UInt64) :
    Option (HostOperation ExpansionId × Nat × List UInt64) :=
  match words with
  | tag :: kind :: a :: b :: c :: d :: token :: n :: _ => do
    if tag = REC_BINDER ∨ tag = REC_REFERENCE then none else
    let data := words.drop OPERATION_WORDS
    if n.toUSize.toNat > data.length then none else
    let keys := data.take n.toUSize.toNat
    let row : ResolverRow := ⟨kind, a, b, c, d, token, keys⟩
    let origins ← decodeOrigins order tokens keys
    pure (⟨row.operation, origins⟩, token.toUSize.toNat, data.drop n.toUSize.toNat)
  | _ => none

theorem read_operation {order : KeyOrder (TokenOrigin π)} {tokens : List (TokenOrigin π)}
    {row : ResolverRow} {op : HostOperation ExpansionId}
    (slice : OriginSlice order tokens row.indices op) (kind : op.kind = row.operation)
    (fits : row.indices.length < 2^64) (small : row.indices.length < 2^System.Platform.numBits)
    (tail : List UInt64) :
    readOperation order tokens (row.words ++ tail) = some (op, row.token.toUSize.toNat, tail) := by
  have size : row.indices.length.toUInt64.toUSize.toNat = row.indices.length := by
    rw [UInt64.toNat_toUSize, show row.indices.length.toUInt64.toNat = row.indices.length from
      Nat.mod_eq_of_lt fits, Nat.mod_eq_of_lt small]
  have different : ¬(operationTag = REC_BINDER ∨ operationTag = REC_REFERENCE) := by decide
  have data : (row.words ++ tail).drop OPERATION_WORDS = row.indices ++ tail := by rfl
  have room : ¬ row.indices.length > (row.indices ++ tail).length := by simp
  simp only [ResolverRow.words, List.cons_append] at data ⊢
  rw [readOperation]
  simp only [different, ↓reduceIte, data, size, room, List.take_left, List.drop_left, (decoded_origins slice).1]
  cases op
  simp
  exact kind.symm

structure OperationStep (π : Type) where
  row : ResolverRow
  state : R
  start : UInt64
  values : List (TokenOrigin π)
  origins : List (TokenOrigin π)

def OperationStep.operation (step : OperationStep π) : HostOperation ExpansionId :=
  ⟨step.row.operation, step.origins.map TokenOrigin.generated⟩

def OperationStep.push (step : OperationStep π) (stop : OriginResumeLoop) :=
  let r := step.row
  pushOperation stop step.state r.kind r.a r.b r.c r.d r.token step.start

structure OperationStep.Valid (step : OperationStep π) (order : KeyOrder (TokenOrigin π))
    (table : List (TokenOrigin π)) : Prop where
  pool : ∃ before, before.length = step.start.toNat ∧ step.state.apool.toList = before ++ step.row.indices
  fits : step.state.apool.size < 2^64
  host : step.row.indices.length < 2^System.Platform.numBits
  lookup : readOrigins table step.row.indices = some step.values
  sorted : OrderedKeys order step.values step.origins

theorem operation_cursor {step : OperationStep π} {order : KeyOrder (TokenOrigin π)}
    {tokens table : List (TokenOrigin π)} (indexed : OrderedKeys order tokens table)
    (valid : step.Valid order table)
    (stop : OriginResumeLoop) (tail : List UInt64) :
    let row := step.row
    let out := step.push stop
    Sufficient (fun f => «push_op$fuel» f step.state row.kind row.a row.b row.c row.d row.token step.start) out ∧
      out.2.apool = step.state.apool.extract 0 step.start.toNat ∧
      readOperation order tokens (out.2.out.toList.drop step.state.out.size ++ tail) =
        some (step.operation, row.token.toUSize.toNat, tail) ∧
      step.operation.generated ⊆ tokens.filterMap TokenOrigin.generated := by
  have slice : OriginSlice order tokens step.row.indices step.operation :=
    ⟨table, step.values, step.origins, indexed, valid.lookup, valid.sorted, rfl⟩
  obtain ⟨before, atStart, pool⟩ := valid.pool
  obtain ⟨emitted, enough⟩ := emitted_operation stop _ step.row _ before atStart pool valid.fits
  have fits : step.row.indices.length < 2^64 := by
    have size := valid.fits
    rw [← Array.length_toList, pool, List.length_append] at size
    omega
  have start : ((originResult step.state step.start step.row.words).2.out.toList.drop
      step.state.out.size) = step.row.words := by
    simp only [originResult, Array.toList_append]
    exact List.drop_left
  dsimp only [OperationStep.push]
  rw [emitted]
  refine ⟨enough, rfl, ?_, generated_origins slice⟩
  rw [start]
  exact read_operation slice rfl fits valid.host tail

variable {h : HostGate α β ExpansionId μ π}

def operationMetadata (h : HostGate α β ExpansionId μ π) (steps : List (OperationStep π))
    (ops : h.operations = steps.map OperationStep.operation)
    (macroVersion : μ → UInt64) (callerVersion : π → UInt64) : Metadata h :=
  ⟨steps.map (fun step => step.row.token.toUSize.toNat), by simp [ops], macroVersion, callerVersion⟩

theorem operation_result (session : UInt64) (version : String)
    (fragment : φ) (g : HostGraph α) (limits : HostLimits g)
    (same : h.numbering.auths = g.auths) (fits : h.rows.words.size < 2^64)
    (z : GateStops) (idx : IndexStops) (stops : WalkStops) (n : Nat)
    (capacity : GraphCapacity (g.layout limits) n)
    {limit next : UInt32} {prior : List ExpansionId} (history : CreationLog session limit h.expansion next prior)
    (tokens table : List (TokenOrigin π)) (order : KeyOrder (TokenOrigin π))
    (indexed : OrderedKeys order tokens table) (known : tokens.filterMap TokenOrigin.generated ⊆ prior)
    {keys : List ExpansionId} (walk : Visits h.expansion (tokens.filterMap TokenOrigin.generated) [] keys)
    (numbered : ∀ e, e ∈ keys ↔ e ∈ h.ids.keys)
    (steps : List (OperationStep π)) (valid : ∀ step ∈ steps, step.Valid order table)
    (ops : h.operations = steps.map OperationStep.operation)
    (macroVersion : μ → UInt64) (callerVersion : π → UInt64)
    (stop : OriginResumeLoop)
    (notes : List String) (cover : NotesCover (g.layout limits) notes)
    (errors : KeyOrder (HostViolation α ExpansionId μ π)) (ids : KeyOrder ExpansionId) :
    let registry := operationMetadata h steps ops macroVersion callerVersion
    let l := g.layout limits
    let graph := searchCalls l stops n
    let out := runGate z graph l.words h.rows.words
    (∀ step ∈ steps, ∀ tail,
      readOperation order tokens ((step.push stop).2.out.toList.drop step.state.out.size ++ tail) =
        some (step.operation, step.row.token.toUSize.toNat, tail)) ∧
    Sufficient (fun f => «fg_gate$fuel» f l.words h.rows.words) out ∧
      ∃ events result, resolveGate registry notes out = some events ∧
        (decodeGate registry notes errors ids out).map (finishGate session version fragment) = some result ∧
        ResultCorrect registry session version fragment errors ids events result := by
  have resolved : ResolvedOrigins h prior := by
    refine ⟨_, keys, known, walk, numbered, ?_⟩
    intro op member
    rw [ops] at member
    obtain ⟨step, seen, rfl⟩ := List.mem_map.mp member
    exact (operation_cursor indexed (valid step seen) stop []).2.2.2
  exact ⟨fun step member tail => (operation_cursor indexed (valid step member) stop tail).2.2.1,
    resolved_result (operationMetadata h steps ops macroVersion callerVersion) session version fragment g limits same fits z idx stops n capacity
      history resolved notes cover errors ids⟩

end Vesper.ForgeCorrespondence

namespace Vesper.ForgeCorrespondence
open TableEquations
open ForgeHost

def binderSteps (stop : OriginResumeLoop) : Nat → OriginResumeLoop
  | 0 => stop
  | k + 1 =>
    let step := «open_$block_push_binder_2» («open_$block_push_binder_4» (binderSteps stop k))
    «open_$block_push_binder_1» step «open_$block_push_binder_3»

def appendResolver (r : R) (scopes : List UInt64) :=
  ((), {r with out := r.out ++ scopes.toArray})

theorem binder_loop (stop : OriginResumeLoop) (scopes : List UInt64)
    (i n start : UInt64) (r : R)
    (read : Segment r.sp (start + i).toNat scopes) (room : i.toNat + scopes.length = n.toNat) :
    binderSteps stop (scopes.length + 1) i n start r = appendResolver r scopes ∧
    Sufficient (fun f => «$block_push_binder_1$fuel» f i n start r) (appendResolver r scopes) := by
  induction scopes generalizing i r with
  | nil =>
    have last : ¬ i < n := by simp [UInt64.lt_iff_toNat_lt, ← room]
    simp only [appendResolver, Array.append_empty]
    constructor
    · rw [List.length_nil, binderSteps]
      simp only [«open_$block_push_binder_1», «open_$block_push_binder_3», Id.run, pure,
        last, decide_false, Bool.false_eq_true, ↓reduceIte]
    · refine ⟨pushExit, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel enough]
      simp only [«$block_push_binder_1$fuel», «$block_push_binder_3$fuel», last, decide_false,
        Bool.false_eq_true, ↓reduceIte]
      rfl
  | cons x rest ih =>
    simp only [List.length_cons] at room
    have more : i < n := by rw [UInt64.lt_iff_toNat_lt]; omega
    have value : sq r.sp (start + i) = x := segment_head read
    let updated := {r with out := r.out.push x}
    obtain ⟨next, cost, fuel⟩ := ih (i + 1) updated
      (by rw [← UInt64.add_assoc]; exact (segment_tail read).1) (by rw [index_next more]; omega)
    have result : appendResolver r (x :: rest) = appendResolver updated rest := by
      simp only [appendResolver, updated, Array.push_eq_append, ← List.toArray_cons, Array.append_assoc]
    rw [result]
    constructor
    · rw [List.length_cons, binderSteps]
      simp only [«open_$block_push_binder_1», «open_$block_push_binder_2», «open_$block_push_binder_4»,
        Id.run, pure, more, decide_true, ↓reduceIte, value]
      exact next
    · refine ⟨cost + pushStride, ?_⟩
      intro f enough
      rw [← Nat.sub_add_cancel (show pushStride ≤ f by omega)]
      simp only [«$block_push_binder_1$fuel», «$block_push_binder_2$fuel», «$block_push_binder_4$fuel»,
        more, decide_true, ↓reduceIte, value]
      exact fuel _ (by omega)

structure BinderRow where
  binder : UInt64
  token : UInt64
  scopes : List UInt64

def BinderRow.words (row : BinderRow) :=
  REC_BINDER :: row.binder :: row.token :: row.scopes.length.toUInt64 :: row.scopes

def pushBinder (stop : OriginResumeLoop) (r : R) (binder token first n : UInt64) :=
  open_push_binder («open_$block_push_binder_0» (binderSteps stop (n.toNat + 1))) r binder token first n

theorem emitted_binder (stop : OriginResumeLoop) (r : R) (row : BinderRow)
    (first : UInt64) (scopes : Segment r.sp first.toNat row.scopes) :
    let n := row.scopes.length.toUInt64
    let out := appendResolver r row.words
    pushBinder stop r row.binder row.token first n = out ∧
      Sufficient (fun f => «push_binder$fuel» f r row.binder row.token first n) out := by
  have bound := segment_bound scopes
  have size : row.scopes.length.toUInt64.toNat = row.scopes.length := Nat.mod_eq_of_lt (by omega)
  let head := (((r.out.push REC_BINDER).push row.binder).push row.token).push row.scopes.length.toUInt64
  let initial := {r with out := head}
  obtain ⟨run, cost, fuel⟩ := binder_loop stop row.scopes 0 row.scopes.length.toUInt64 first initial
    (by simpa using scopes) (by simp [size])
  have report : appendResolver r row.words = appendResolver initial row.scopes := by
    have append : r.out ++ row.words.toArray = head ++ row.scopes.toArray := by
      apply Array.toList_inj.mp
      simp [head, BinderRow.words]
    simp only [appendResolver, initial, append]
  dsimp only
  rw [report]
  constructor
  · unfold pushBinder
    rw [size]
    exact run
  · refine ⟨cost + pushEntry, ?_⟩
    intro f enough
    rw [← Nat.sub_add_cancel (show pushEntry ≤ f by omega)]
    simp only [«push_binder$fuel», «$block_push_binder_0$fuel»]
    exact fuel _ (by omega)

structure ReferenceRow where
  token : UInt64
  symbol : UInt64
  resolution : Res
  pre : UInt64

def ReferenceRow.words (row : ReferenceRow) :=
  [REC_REFERENCE, row.token, row.symbol, row.resolution.tag, row.resolution.a, row.resolution.b, row.pre]

theorem emitted_reference (r : R) (row : ReferenceRow) :
    push_reference r row.token row.symbol row.resolution row.pre = appendResolver r row.words := by
  simp only [push_reference, «$block_push_reference_0», Id.run, pure, appendResolver]
  have append : r.out ++ row.words.toArray =
      ((((((r.out.push REC_REFERENCE).push row.token).push row.symbol).push row.resolution.tag).push
        row.resolution.a).push row.resolution.b).push row.pre := by
    apply Array.toList_inj.mp
    simp [ReferenceRow.words]
  rw [append]
  rfl

variable {π : Type}

inductive ResolverWrite (π : Type) where
  | binder (state : R) (first : UInt64) (row : BinderRow)
  | reference (state : R) (row : ReferenceRow)
  | operation (step : OperationStep π)

def ResolverWrite.before : ResolverWrite π → R
  | .binder state _ _ | .reference state _ => state
  | .operation step => step.state

def ResolverWrite.words : ResolverWrite π → List UInt64
  | .binder _ _ row => row.words
  | .reference _ row => row.words
  | .operation step => step.row.words

def ResolverWrite.op : ResolverWrite π → Option (OperationStep π)
  | .operation step => some step
  | _ => none

def ResolverWrite.Valid (order : KeyOrder (TokenOrigin π)) (table : List (TokenOrigin π)) :
    ResolverWrite π → Prop
  | .binder r first row => Segment r.sp first.toNat row.scopes ∧
      row.scopes.length < 2^System.Platform.numBits
  | .reference _ _ => True
  | .operation step => step.Valid order table

def ResolverWrite.run (stop : OriginResumeLoop) : ResolverWrite π → Unit × R
  | .binder state first row =>
    pushBinder stop state row.binder row.token first row.scopes.length.toUInt64
  | .reference state row => push_reference state row.token row.symbol row.resolution row.pre
  | .operation step => step.push stop

def ResolverWrite.Converges (writer : ResolverWrite π) (result : Unit × R) : Prop :=
  match writer with
  | .binder state first row =>
    Sufficient (fun f => «push_binder$fuel» f state row.binder row.token first row.scopes.length.toUInt64) result
  | .reference state row => push_reference state row.token row.symbol row.resolution row.pre = result
  | .operation step =>
    let row := step.row
    Sufficient (fun f => «push_op$fuel» f step.state row.kind row.a row.b row.c row.d row.token step.start) result

theorem writer_output {order : KeyOrder (TokenOrigin π)} {table : List (TokenOrigin π)}
    {writer : ResolverWrite π} (valid : writer.Valid order table) (stop : OriginResumeLoop) :
    writer.Converges (writer.run stop) ∧
      (writer.run stop).2.out.toList = writer.before.out.toList ++ writer.words := by
  cases writer with
  | binder state first row =>
    obtain ⟨run, bound⟩ := emitted_binder stop state row first valid.1
    rw [ResolverWrite.run, run]
    exact ⟨bound, by simp [appendResolver, ResolverWrite.before, ResolverWrite.words]⟩
  | reference state row =>
    refine ⟨rfl, ?_⟩
    rw [ResolverWrite.run, emitted_reference]
    simp [appendResolver, ResolverWrite.before, ResolverWrite.words]
  | operation step =>
    obtain ⟨before, atStart, pool⟩ := valid.pool
    obtain ⟨run, bound⟩ := emitted_operation stop _ step.row _ before atStart pool valid.fits
    rw [ResolverWrite.run, OperationStep.push, run]
    exact ⟨bound, by simp [originResult, ResolverWrite.before, ResolverWrite.words]⟩

abbrev ResolverItem := HostOperation ExpansionId × Nat

def projected (step : OperationStep π) : ResolverItem :=
  (step.operation, step.row.token.toUSize.toNat)

def readResolver (order : KeyOrder (TokenOrigin π)) (tokens : List (TokenOrigin π)) :
    Nat → List UInt64 → Option (List ResolverItem)
  | _, [] => some []
  | 0, _ :: _ => none
  | fuel + 1, tag :: rest => do
    let words := tag :: rest
    if tag = REC_BINDER then
      let n ← words[BINDER_WORDS - 1]?
      readResolver order tokens fuel (words.drop (BINDER_WORDS + n.toUSize.toNat))
    else if tag = REC_REFERENCE then
      readResolver order tokens fuel (words.drop REFERENCE_WORDS)
    else
      let (op, token, after) ← readOperation order tokens words
      return (op, token) :: (← readResolver order tokens fuel after)

theorem header_width (capacity : UInt64) : (header capacity).size = OUT_WORDS := by
  rfl

theorem binder_cursor {order : KeyOrder (TokenOrigin π)} {tokens : List (TokenOrigin π)}
    (fuel : Nat) (row : BinderRow) (tail : List UInt64)
    (fits : row.scopes.length < 2^64) (small : row.scopes.length < 2^System.Platform.numBits) :
    readResolver order tokens (fuel + 1) (row.words ++ tail) = readResolver order tokens fuel tail := by
  have count : (row.words ++ tail)[BINDER_WORDS - 1]? = some row.scopes.length.toUInt64 := by rfl
  have drop : (row.words ++ tail).drop BINDER_WORDS = row.scopes ++ tail := by rfl
  have size : row.scopes.length.toUInt64.toUSize.toNat = row.scopes.length := by
    rw [UInt64.toNat_toUSize, show row.scopes.length.toUInt64.toNat = row.scopes.length from
      Nat.mod_eq_of_lt fits, Nat.mod_eq_of_lt small]
  simp only [BinderRow.words, List.cons_append] at count drop ⊢
  rw [readResolver]
  simp only [↓reduceIte, count, Option.bind_eq_bind, Option.bind_some, size, ← List.drop_drop, drop, List.drop_left]

theorem reference_cursor {order : KeyOrder (TokenOrigin π)} {tokens : List (TokenOrigin π)}
    (fuel : Nat) (row : ReferenceRow) (tail : List UInt64) :
    readResolver order tokens (fuel + 1) (row.words ++ tail) = readResolver order tokens fuel tail := by
  rfl

theorem skip_operation {order : KeyOrder (TokenOrigin π)} {tokens table : List (TokenOrigin π)}
    (indexed : OrderedKeys order tokens table) (fuel : Nat) (step : OperationStep π)
    (valid : step.Valid order table) (tail : List UInt64) :
    readResolver order tokens (fuel + 1) (step.row.words ++ tail) =
      (readResolver order tokens fuel tail).map (projected step :: ·) := by
  have slice : OriginSlice order tokens step.row.indices step.operation :=
    ⟨table, step.values, step.origins, indexed, valid.lookup, valid.sorted, rfl⟩
  have fits : step.row.indices.length < 2^64 := by
    obtain ⟨_, _, pool⟩ := valid.pool
    have size := valid.fits
    rw [← Array.length_toList, pool, List.length_append] at size
    omega
  have read := read_operation slice rfl fits valid.host tail
  simp only [ResolverRow.words, List.cons_append] at read ⊢
  rw [readResolver]
  simp only [show operationTag ≠ REC_BINDER by decide, show operationTag ≠ REC_REFERENCE by decide,
    ↓reduceIte, read, Option.bind_eq_bind, Option.bind_some]
  cases readResolver order tokens fuel tail <;> rfl

variable {α β μ φ : Type}

-- Updates to the remaining resolver fields are unrestricted between writes.
-- Only the unbroken output buffer and the local writer contracts matter.
inductive ResolverWrites (order : KeyOrder (TokenOrigin π)) (table : List (TokenOrigin π))
    (stop : OriginResumeLoop) : Words → List (ResolverWrite π) → Words → Prop where
  | done {out} : ResolverWrites order table stop out [] out
  | next {writer : ResolverWrite π} {rest out} (valid : writer.Valid order table)
      (later : ResolverWrites order table stop (writer.run stop).2.out rest out) :
      ResolverWrites order table stop writer.before.out (writer :: rest) out

theorem writes_layout {order : KeyOrder (TokenOrigin π)} {table : List (TokenOrigin π)}
    {stop : OriginResumeLoop} {initial out : Words} {writers : List (ResolverWrite π)}
    (trace : ResolverWrites order table stop initial writers out) :
    out.toList = initial.toList ++ writers.flatMap ResolverWrite.words ∧
      ∀ w ∈ writers, w.Valid order table ∧ w.Converges (w.run stop) := by
  induction trace with
  | done => simp
  | next valid _ ih =>
    obtain ⟨enough, layout⟩ := writer_output valid stop
    refine ⟨by simp [ih.1, layout], ?_⟩
    intro w member
    rcases List.mem_cons.mp member with rfl | later
    · exact ⟨valid, enough⟩
    · exact ih.2 _ later

theorem resolver_cursor {order : KeyOrder (TokenOrigin π)} {tokens table : List (TokenOrigin π)}
    (indexed : OrderedKeys order tokens table) (writers : List (ResolverWrite π))
    (valid : ∀ w ∈ writers, w.Valid order table) (fuel : Nat) (room : writers.length ≤ fuel) :
    readResolver order tokens fuel (writers.flatMap ResolverWrite.words) =
      some ((writers.filterMap ResolverWrite.op).map projected) := by
  induction writers generalizing fuel with
  | nil => cases fuel <;> rfl
  | cons w rest ih =>
    cases fuel with
    | zero => simp at room
    | succ fuel =>
      have tail := ih (fun w h => valid w (by simp [h])) fuel (by simpa using room)
      have head := valid w (by simp)
      rw [List.flatMap_cons, List.filterMap_cons]
      cases w with
      | binder state first row =>
        have bound := segment_bound head.1
        rw [ResolverWrite.words, binder_cursor _ _ _ (by omega) head.2]
        exact tail
      | reference state row =>
        rw [ResolverWrite.words, reference_cursor]
        exact tail
      | operation step =>
        rw [ResolverWrite.words, skip_operation indexed _ step head, tail]
        rfl

def resolveOperations (order : KeyOrder (TokenOrigin π)) (tokens : List (TokenOrigin π)) (report : Words) :=
  readResolver order tokens report.size (report.toList.drop OUT_WORDS)

theorem stream_cursor {order : KeyOrder (TokenOrigin π)} {tokens table : List (TokenOrigin π)}
    (indexed : OrderedKeys order tokens table) {capacity : UInt64} {stop : OriginResumeLoop}
    {writers : List (ResolverWrite π)} {out : Words} (trace : ResolverWrites order table stop (header capacity) writers out)
    (report : Words) (layout : report.toList.drop OUT_WORDS = out.toList.drop OUT_WORDS) :
    resolveOperations order tokens report = some ((writers.filterMap ResolverWrite.op).map projected) ∧
      ∀ w ∈ writers, w.Valid order table ∧ w.Converges (w.run stop) := by
  obtain ⟨written, valid⟩ := writes_layout trace
  have drop : report.toList.drop OUT_WORDS = writers.flatMap ResolverWrite.words := by
    rw [layout, written, ← header_width capacity, ← Array.length_toList, List.drop_left]
  have bound : ∀ ws : List (ResolverWrite π), ws.length ≤ (ws.flatMap ResolverWrite.words).length := by
    intro ws
    induction ws with
    | nil => simp
    | cons w rest ih =>
      have pos : 0 < w.words.length := by
        cases w <;> simp [ResolverWrite.words, BinderRow.words, ReferenceRow.words, ResolverRow.words]
      rw [List.length_cons, List.flatMap_cons, List.length_append]
      omega
  have enough := bound writers
  rw [← drop, List.length_drop, show report.toList.length = report.size by simp] at enough
  rw [resolveOperations, drop]
  exact ⟨resolver_cursor indexed writers (fun w h => (valid w h).1) _ (by omega), valid⟩

inductive HeaderUpdates : Words → Words → Prop where
  | start {out} : HeaderUpdates out out
  | write {initial out i v} : HeaderUpdates initial out → i < OUT_WORDS →
      HeaderUpdates initial (out.setIfInBounds i v)

theorem header_updates {initial out : Words} (updates : HeaderUpdates initial out) :
    out.toList.drop OUT_WORDS = initial.toList.drop OUT_WORDS := by
  induction updates with
  | start => rfl
  | write prior bound ih =>
    rw [← ih]
    apply List.ext_getElem?
    intro k
    rw [List.getElem?_drop, List.getElem?_drop, Array.getElem?_toList, Array.getElem?_toList,
      Array.getElem?_setIfInBounds_ne (by omega)]

variable {h : HostGate α β ExpansionId μ π}

theorem stream_result (session : UInt64) (version : String)
    (fragment : φ) (g : HostGraph α) (limits : HostLimits g)
    (same : h.numbering.auths = g.auths) (fits : h.rows.words.size < 2^64)
    (z : GateStops) (idx : IndexStops) (stops : WalkStops) (n : Nat)
    (capacity : GraphCapacity (g.layout limits) n)
    {limit next : UInt32} {prior : List ExpansionId} (history : CreationLog session limit h.expansion next prior)
    (tokens table : List (TokenOrigin π)) (order : KeyOrder (TokenOrigin π))
    (indexed : OrderedKeys order tokens table) (known : tokens.filterMap TokenOrigin.generated ⊆ prior)
    {keys : List ExpansionId} (walk : Visits h.expansion (tokens.filterMap TokenOrigin.generated) [] keys)
    (numbered : ∀ e, e ∈ keys ↔ e ∈ h.ids.keys)
    (macroVersion : μ → UInt64) (callerVersion : π → UInt64)
    {capacityHint : UInt64} {stop : OriginResumeLoop} {writers : List (ResolverWrite π)} {raw report : Words}
    (trace : ResolverWrites order table stop (header capacityHint) writers raw)
    (updates : HeaderUpdates raw report)
    (decoded : (resolveOperations order tokens report).map (List.map Prod.fst) = some h.operations)
    (notes : List String) (cover : NotesCover (g.layout limits) notes)
    (errors : KeyOrder (HostViolation α ExpansionId μ π)) (ids : KeyOrder ExpansionId) :
    let steps := writers.filterMap ResolverWrite.op
    resolveOperations order tokens report = some (steps.map projected) ∧
    (∀ writer ∈ writers, writer.Converges (writer.run stop)) ∧
    ∃ ops : h.operations = steps.map OperationStep.operation,
    let registry := operationMetadata h steps ops macroVersion callerVersion
    let l := g.layout limits
    let graph := searchCalls l stops n
    let out := runGate z graph l.words h.rows.words
    Sufficient (fun f => «fg_gate$fuel» f l.words h.rows.words) out ∧
      ∃ events result, resolveGate registry notes out = some events ∧
        (decodeGate registry notes errors ids out).map (finishGate session version fragment) = some result ∧
        ResultCorrect registry session version fragment errors ids events result := by
  obtain ⟨read, valid⟩ := stream_cursor indexed trace report (header_updates updates)
  let steps := writers.filterMap ResolverWrite.op
  have ops : h.operations = steps.map OperationStep.operation := by
    rw [read, Option.map_some, List.map_map] at decoded
    exact (Option.some.inj decoded).symm
  have stepsOk : ∀ step ∈ steps, step.Valid order table := by
    intro step member
    obtain ⟨w, seen, same⟩ := List.mem_filterMap.mp member
    cases w with
    | binder | reference => contradiction
    | operation x =>
      obtain rfl := Option.some.inj same
      exact (valid _ seen).1
  refine ⟨read, fun w seen => (valid w seen).2, ops, ?_⟩
  exact (operation_result session version fragment g limits same fits z idx stops n capacity
    history tokens table order indexed known walk numbered steps stepsOk ops macroVersion callerVersion
    stop notes cover errors ids).2

theorem begin_rejects_unfinished_parent (known isMacro packageKnown : Bool)
    (parentSession hostSession status : UInt64)
    (notDone : status ≠ finishedStatus) :
    fg_host_check_begin_expansion known isMacro true packageKnown parentSession hostSession status ≠ 0 := by
  intro ok
  obtain ⟨_, _, _, finished⟩ :=
    (emitted_begin known isMacro true packageKnown parentSession hostSession status).mp ok
  exact notDone finished

theorem forge_boundary_confinement
    (trace : List Vesper.AnvilIntegrationSafety.BoundaryStage)
    (caller : Vesper.AnvilIntegrationSafety.Caps)
    (ok : Vesper.AnvilIntegrationSafety.admitBoundary caller trace = true) :
    (∀ stage ∈ trace,
      Vesper.AnvilIntegrationSafety.CapabilitySubset stage.grant stage.emitted ∧
      Vesper.AnvilIntegrationSafety.CapabilitySubset caller stage.emitted ∧
      Vesper.AnvilIntegrationSafety.CapabilitySubset caller stage.forwarded) ∧
    (∀ stage ∈ trace,
      stage.surface = Vesper.AnvilIntegrationSafety.BoundarySurface.editorInvoke →
        stage.emitted.size = 0) := by
  refine ⟨?_, ?_⟩
  · intro stage mem
    obtain ⟨gSub, cEmits, cFwd, _⟩ :=
      Vesper.AnvilIntegrationSafety.unified_authority_boundary trace caller ok stage mem
    exact ⟨gSub, cEmits, cFwd⟩
  · intro stage mem isEd
    exact Vesper.AnvilIntegrationSafety.editor_boundary_zero_authority trace caller ok stage mem isEd

end Vesper.ForgeCorrespondence
