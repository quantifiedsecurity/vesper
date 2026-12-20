namespace Vesper.ModalCorrespondence.GraphRun
open TableEquations
noncomputable section

abbrev Driver := Array TypeNode → Array ListRef → Array UInt32 → Array GenericNode →
  UInt32 → UInt32 → (UInt32 → UInt32) → (UInt32 → UInt64) → (UInt32 → UInt64) →
  UInt32 → UInt32 → UInt32 → UInt64
abbrev Environment := ModalBits → UInt32 → UInt32 → UInt32 → (UInt32 → UInt64) →
  Array ListRef → (UInt32 → UInt64) → UInt32 → (UInt32 → UInt32) → Array UInt32 →
  Array GenericNode → Array TypeNode → UInt64
abbrev Search := UInt64 → UInt64 → UInt64 → TypeNode → Environment
abbrev Fold := UInt64 → UInt64 → UInt32 → UInt64 → Environment

structure Cut where
  run : Driver
  aliases : Search
  generics : Search
  children : Fold

def steps : Nat → Cut → Cut
  | 0, k => k
  | d + 1, k =>
    let p := steps d k
    let window := «open_$block_field_facts_37» p.children
    let args := «open_$block_field_facts_3» («open_$block_field_facts_35» window)
      («open_$block_field_facts_36» window)
    let named := «open_$block_field_facts_1» p.aliases
    let tuple := «open_$block_field_facts_32» («open_$block_field_facts_33» («open_$block_field_facts_29» args))
    let other := «open_$block_field_facts_2» «open_$block_field_facts_27»
      («open_$block_field_facts_28» «open_$block_field_facts_31» tuple)
    let aliases := «open_$block_field_facts_4»
      («open_$block_field_facts_5» «open_$block_field_facts_7»
        («open_$block_field_facts_8» («open_$block_field_facts_9» («open_$block_field_facts_11» p.aliases))))
      («open_$block_field_facts_6» p.generics)
    let bump := «open_$block_field_facts_15» («open_$block_field_facts_22» p.generics)
    let test := «open_$block_field_facts_16» «open_$block_field_facts_18»
      («open_$block_field_facts_19» («open_$block_field_facts_20» bump))
    let nominal := «open_$block_field_facts_14» «open_$block_field_facts_23»
      («open_$block_field_facts_24» («open_$block_field_facts_25» args))
    let generics := «open_$block_field_facts_12»
      («open_$block_field_facts_13» test («open_$block_field_facts_17» bump)) nominal
    let children := «open_$block_field_facts_38»
      («open_$block_field_facts_39» p.run («open_$block_field_facts_41» p.children))
      «open_$block_field_facts_40»
    ⟨«open_field_facts» («open_$block_field_facts_0» named other), aliases, generics, children⟩

structure Inputs where
  q : QueryTables
  rows : Array GenericNode
  aliases : UInt32
  params : UInt32
  capsule : UInt32
  nominal : UInt32 → UInt64

abbrev Execution := Nat → Nat → Nat → Cut → BaseResume → MarkResume → UInt64 × Option UInt64

def Stable (exec : Execution) (answer : UInt64) : Prop :=
  ∃ limit : Nat, ∀ d fuel depth, limit ≤ d → limit ≤ fuel → limit ≤ depth →
    ∀ k b a, exec d fuel depth k b a = (answer, some answer)

variable (x : Inputs)

def execute (t : UInt32) : Execution := fun d fuel depth k b a =>
  let q := x.q
  let base := baseRun q depth b
  let marks := markRun q depth a
  ((steps d k).run q.types q.lists q.pool x.rows q.missing x.capsule base marks x.nominal t x.params x.aliases,
   «field_facts$fuel» (m := Option) fuel q.types q.lists q.pool x.rows q.missing x.capsule
     base marks x.nominal t x.params x.aliases)

def aliasesAt (i bound : UInt64) (node : TypeNode) (bits : UInt64) : Execution := fun d fuel depth k b a =>
  let q := x.q
  let base := baseRun q depth b
  let marks := markRun q depth a
  ((steps d k).aliases i bound bits node layout x.aliases x.capsule x.params x.nominal
     q.lists marks q.missing base q.pool x.rows q.types,
   «$block_field_facts_4$fuel» (m := Option) fuel i bound bits node layout x.aliases x.capsule x.params
     x.nominal q.lists marks q.missing base q.pool x.rows q.types)

def genericsAt (i bound : UInt64) (node : TypeNode) (bits : UInt64) : Execution := fun d fuel depth k b a =>
  let q := x.q
  let base := baseRun q depth b
  let marks := markRun q depth a
  ((steps d k).generics i bound bits node layout x.aliases x.capsule x.params x.nominal
     q.lists marks q.missing base q.pool x.rows q.types,
   «$block_field_facts_12$fuel» (m := Option) fuel i bound bits node layout x.aliases x.capsule x.params
     x.nominal q.lists marks q.missing base q.pool x.rows q.types)

def childrenAt (i bound : UInt64) (args : UInt32) (bits : UInt64) : Execution := fun d fuel depth k b a =>
  let q := x.q
  let base := baseRun q depth b
  let marks := markRun q depth a
  ((steps d k).children i bound args bits layout x.aliases x.capsule x.params x.nominal
     q.lists marks q.missing base q.pool x.rows q.types,
   «$block_field_facts_38$fuel» (m := Option) fuel i bound args bits layout x.aliases x.capsule x.params
     x.nominal q.lists marks q.missing base q.pool x.rows q.types)

theorem actual_layout : modal_bits = layout := by rfl

def spanLength (id : UInt32) := list_len x.q.lists id
def spanWord (id : UInt32) (i : Nat) := list_at x.q.lists x.q.pool x.q.missing id i.toUInt64

def Ready (t : UInt32) (marks bits : UInt64) :=
  Stable (execute x t) bits ∧
    ∃ limit : Nat, ∀ depth, limit ≤ depth → ∀ a, markRun x.q depth a t = marks

def childExit : Nat := 2
def childBack : Nat := 3

theorem child_loop (args : UInt32) (limit : UInt64) (rows : List FieldRead)
    (read : ∀ row ∈ rows, Ready x row.id row.declared row.bits)
    (i : UInt64) (bits : UInt64) (range : i.toNat + rows.length = limit.toNat)
    (ids : rows.map FieldRead.id = (List.range' i.toNat rows.length).map (spanWord x args)) :
    Stable (childrenAt x i limit args bits) (accumulate rows bits) := by
  induction rows generalizing i bits with
  | nil =>
    have eq : i = limit := UInt64.toNat_inj.mp range
    subst i
    refine ⟨childExit, ?_⟩
    intro d fuel depth hd hf _ k b a
    unfold childExit at hd hf
    obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le' (show 1 ≤ d by omega)
    obtain ⟨fuel, rfl⟩ := Nat.exists_eq_add_of_le' hf
    simp [childrenAt, steps, accumulate, Id.run, pure, «open_$block_field_facts_38»,
      «$block_field_facts_38$fuel», «open_$block_field_facts_40», «$block_field_facts_40$fuel»]
  | cons row tail ih =>
    simp only [List.length_cons, List.map_cons, List.range'_succ, List.cons.injEq] at ids
    have lt : i < limit := UInt64.lt_iff_toNat_lt.mpr (by simp only [List.length_cons] at range; omega)
    have next := cursor_step i limit lt
    obtain ⟨⟨first, run⟩, ⟨marks, ann⟩⟩ := read row List.mem_cons_self
    let joined := join_argument bits row.bits row.declared layout
    obtain ⟨rest, more⟩ := ih (fun r h => read r (List.mem_cons_of_mem _ h)) (i + 1) joined
      (by simp only [List.length_cons] at range; omega) (by rw [next]; exact ids.2)
    refine ⟨max (max first marks) rest + childBack, ?_⟩
    intro d fuel depth hd hf hp k b a
    unfold childBack at hd hf hp
    obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le' (show 1 ≤ d by omega)
    obtain ⟨fuel, rfl⟩ := Nat.exists_eq_add_of_le' (show childBack ≤ fuel by unfold childBack; omega)
    unfold childBack at hf
    have child := run d (fuel + 1) depth (by omega) (by omega) (by omega) k b a
    have declared := ann depth (by omega) a
    have cont := more d fuel depth (by omega) (by omega) (by omega) k b a
    have word : list_at x.q.lists x.q.pool x.q.missing args i = row.id := by
      simpa [spanWord] using ids.1.symm
    simp only [execute, Prod.mk.injEq] at child
    simp only [childrenAt, joined] at cont
    change _ = (accumulate tail joined, some (accumulate tail joined))
    simpa [-UInt64.toNat_add, childrenAt, childBack, steps, lt, word, child.1, child.2,
      apply_bits, declared, joined, Id.run, pure, «open_$block_field_facts_38»,
        «$block_field_facts_38$fuel», «open_$block_field_facts_39», «$block_field_facts_39$fuel»,
        «open_$block_field_facts_41», «$block_field_facts_41$fuel»] using cont

def genericRow (i : Nat) := x.rows[(spanWord x x.params i).toNat]?.map GenericNode.name
def genericNames (start count : Nat) := (List.range' start count).filterMap (genericRow x)
def aliasNames (start count : Nat) := (List.range' start count).map (spanWord x x.aliases)

def genericBack : Nat := 7
def genericAbsentCredit : Nat := 2

theorem generic_loop (node : TypeNode) (bits answer : UInt64)
    (i limit : UInt64) (n : Nat) (range : i.toNat + n = limit.toNat)
    (yes : node.a ∈ genericNames x i.toNat n → answer = bits)
    (no : node.a ∉ genericNames x i.toNat n → Stable (genericsAt x limit limit node bits) answer) :
    Stable (genericsAt x i limit node bits) answer := by
  induction n generalizing i with
  | zero =>
    have eq : i = limit := UInt64.toNat_inj.mp range
    subst i
    exact no (by simp [genericNames])
  | succ n ih =>
    have lt : i < limit := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have next := cursor_step i limit lt
    let pos := (list_at x.q.lists x.q.pool x.q.missing x.params i).toNat
    have splitNames : node.a ∈ genericNames x i.toNat (n + 1) ↔
        (x.rows[pos]?.map GenericNode.name = some node.a ∨
          node.a ∈ genericNames x (i + 1).toNat n) := by
      simp [genericNames, List.range'_succ, next, genericRow, spanWord, pos]
    by_cases hit : x.rows[pos]?.map GenericNode.name = some node.a
    · have eq := yes (splitNames.mpr (.inl hit))
      obtain ⟨row, found, same⟩ := Option.map_eq_some_iff.mp hit
      refine ⟨genericBack, ?_⟩
      intro d fuel depth hd hf _ k b a
      unfold genericBack at hd hf
      obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le' (show 1 ≤ d by omega)
      obtain ⟨fuel, rfl⟩ := Nat.exists_eq_add_of_le' hf
      unfold pos at found
      simp [genericsAt, steps, lt, Id.run, pure, arena_width, found, same, eq, «open_$block_field_facts_12»,
        «$block_field_facts_12$fuel», «open_$block_field_facts_13», «$block_field_facts_13$fuel»,
        «open_$block_field_facts_16», «$block_field_facts_16$fuel», «open_$block_field_facts_18»,
        «$block_field_facts_18$fuel»]
    · obtain ⟨rest, more⟩ := ih (i + 1) (by omega) (fun h => yes (splitNames.mpr (.inr h)))
        (fun h => no (by rw [splitNames]; exact not_or.mpr ⟨hit, h⟩))
      refine ⟨rest + genericBack, ?_⟩
      intro d fuel depth hd hf hp k b a
      unfold genericBack at hd hf hp
      obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le' (show 1 ≤ d by omega)
      obtain ⟨fuel, rfl⟩ := Nat.exists_eq_add_of_le' (show genericBack ≤ fuel by unfold genericBack; omega)
      unfold genericBack at hf
      unfold pos at hit
      cases found : x.rows[(list_at x.q.lists x.q.pool x.q.missing x.params i).toNat]? with
      | none =>
        have cont := more d (fuel + genericAbsentCredit) depth (by omega)
          (by unfold genericAbsentCredit; omega) (by omega) k b a
        simpa [-UInt64.toNat_add, genericsAt, steps, lt, Id.run, pure, arena_width, found,
          genericBack, genericAbsentCredit, «open_$block_field_facts_12», «$block_field_facts_12$fuel»,
            «open_$block_field_facts_13», «$block_field_facts_13$fuel», «open_$block_field_facts_17»,
            «$block_field_facts_17$fuel», «open_$block_field_facts_15», «$block_field_facts_15$fuel»,
            «open_$block_field_facts_22», «$block_field_facts_22$fuel»] using cont
      | some row =>
        have neq : row.name ≠ node.a := by simpa [found] using hit
        have cont := more d fuel depth (by omega) (by omega) (by omega) k b a
        simpa [-UInt64.toNat_add, genericsAt, steps, lt, Id.run, pure, arena_width, found,
          neq, genericBack, «open_$block_field_facts_12», «$block_field_facts_12$fuel»,
            «open_$block_field_facts_13», «$block_field_facts_13$fuel», «open_$block_field_facts_16»,
            «$block_field_facts_16$fuel», «open_$block_field_facts_19», «$block_field_facts_19$fuel»,
            «open_$block_field_facts_20», «$block_field_facts_20$fuel», «open_$block_field_facts_15»,
            «$block_field_facts_15$fuel», «open_$block_field_facts_22»,
            «$block_field_facts_22$fuel»] using cont

def aliasExit : Nat := 2
def aliasBack : Nat := 5

theorem alias_loop (node : TypeNode) (bits answer : UInt64)
    (i limit : UInt64) (n : Nat) (range : i.toNat + n = limit.toNat)
    (yes : node.a ∈ aliasNames x i.toNat n → answer = bits)
    (no : node.a ∉ aliasNames x i.toNat n →
      Stable (genericsAt x 0 (spanLength x x.params) node bits) answer) :
    Stable (aliasesAt x i limit node bits) answer := by
  induction n generalizing i with
  | zero =>
    have eq : i = limit := UInt64.toNat_inj.mp range
    subst i
    obtain ⟨rest, more⟩ := no (by simp [aliasNames])
    refine ⟨rest + aliasExit, ?_⟩
    intro d fuel depth hd hf hp k b a
    unfold aliasExit at hd hf hp
    obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le' (show 1 ≤ d by omega)
    obtain ⟨fuel, rfl⟩ := Nat.exists_eq_add_of_le' (show aliasExit ≤ fuel by unfold aliasExit; omega)
    unfold aliasExit at hf
    have cont := more d fuel depth (by omega) (by omega) (by omega) k b a
    simpa [aliasesAt, genericsAt, aliasExit, spanLength, steps, Id.run, pure, «open_$block_field_facts_4»,
      «$block_field_facts_4$fuel», «open_$block_field_facts_6», «$block_field_facts_6$fuel»] using cont
  | succ n ih =>
    have lt : i < limit := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have next := cursor_step i limit lt
    have splitNames : node.a ∈ aliasNames x i.toNat (n + 1) ↔
        (node.a = list_at x.q.lists x.q.pool x.q.missing x.aliases i ∨
          node.a ∈ aliasNames x (i + 1).toNat n) := by
      simp [aliasNames, List.range'_succ, next, spanWord]
    by_cases hit : node.a = list_at x.q.lists x.q.pool x.q.missing x.aliases i
    · have eq := yes (splitNames.mpr (.inl hit))
      refine ⟨aliasBack, ?_⟩
      intro d fuel depth hd hf _ k b a
      unfold aliasBack at hd hf
      obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le' (show 1 ≤ d by omega)
      obtain ⟨fuel, rfl⟩ := Nat.exists_eq_add_of_le' hf
      simp [aliasesAt, steps, lt, Id.run, pure, eq, hit, «open_$block_field_facts_4»,
        «$block_field_facts_4$fuel», «open_$block_field_facts_5», «$block_field_facts_5$fuel»,
        «open_$block_field_facts_7», «$block_field_facts_7$fuel»]
    · obtain ⟨rest, more⟩ := ih (i + 1) (by omega) (fun h => yes (splitNames.mpr (.inr h)))
        (fun h => no (by rw [splitNames]; exact not_or.mpr ⟨hit, h⟩))
      refine ⟨rest + aliasBack, ?_⟩
      intro d fuel depth hd hf hp k b a
      unfold aliasBack at hd hf hp
      obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le' (show 1 ≤ d by omega)
      obtain ⟨fuel, rfl⟩ := Nat.exists_eq_add_of_le' (show aliasBack ≤ fuel by unfold aliasBack; omega)
      unfold aliasBack at hf
      have cont := more d fuel depth (by omega) (by omega) (by omega) k b a
      simpa [-UInt64.toNat_add, aliasesAt, steps, lt, Id.run, pure, hit,
        aliasBack, «open_$block_field_facts_4», «$block_field_facts_4$fuel», «open_$block_field_facts_5»,
          «$block_field_facts_5$fuel», «open_$block_field_facts_8», «$block_field_facts_8$fuel»,
          «open_$block_field_facts_9», «$block_field_facts_9$fuel», «open_$block_field_facts_11»,
          «$block_field_facts_11$fuel»] using cont

def binderNames := aliasNames x 0 (spanLength x x.aliases).toNat ++
  genericNames x 0 (spanLength x x.params).toNat

def nominalBack : Nat := 7

theorem named_scan (node : TypeNode) (named : node.kind = namedTag) (bits answer : UInt64)
    (yes : node.a ∈ binderNames x → answer = bits)
    (stop : node.a ∉ binderNames x → node.a = x.capsule → answer = bits ||| x.nominal node.a)
    (go : node.a ∉ binderNames x → node.a ≠ x.capsule →
      Stable (childrenAt x 0 (spanLength x node.b) node.b (bits ||| x.nominal node.a)) answer) :
    Stable (aliasesAt x 0 (spanLength x x.aliases) node bits) answer := by
  apply alias_loop x node bits answer _ _ (spanLength x x.aliases).toNat (by simp)
  · intro mem
    exact yes (List.mem_append.mpr (.inl mem))
  intro noAlias
  apply generic_loop x node bits answer _ _ (spanLength x x.params).toNat (by simp)
  · intro mem
    exact yes (List.mem_append.mpr (.inr mem))
  intro noParam
  have free : node.a ∉ binderNames x := fun h => (List.mem_append.mp h).elim noAlias noParam
  by_cases same : node.a = x.capsule
  · refine ⟨nominalBack, ?_⟩
    intro d fuel depth hd hf _ k b a
    unfold nominalBack at hd hf
    obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le' (show 1 ≤ d by omega)
    obtain ⟨fuel, rfl⟩ := Nat.exists_eq_add_of_le' hf
    simp [genericsAt, steps, Id.run, pure, stop free same, apply_bits, same, «open_$block_field_facts_12»,
      «$block_field_facts_12$fuel», «open_$block_field_facts_14», «$block_field_facts_14$fuel»,
      «open_$block_field_facts_23», «$block_field_facts_23$fuel»]
  obtain ⟨rest, more⟩ := go free same
  refine ⟨rest + nominalBack, ?_⟩
  intro d fuel depth hd hf hp k b a
  unfold nominalBack at hd hf hp
  obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le' (show 1 ≤ d by omega)
  obtain ⟨fuel, rfl⟩ := Nat.exists_eq_add_of_le' (show nominalBack ≤ fuel by unfold nominalBack; omega)
  unfold nominalBack at hf
  have cont := more d fuel depth (by omega) (by omega) (by omega) k b a
  unfold namedTag at named
  simpa [genericsAt, childrenAt, steps, Id.run, pure, nominalBack, spanLength, same, named, apply_bits,
    «open_$block_field_facts_12», «$block_field_facts_12$fuel», «open_$block_field_facts_14»,
      «$block_field_facts_14$fuel», «open_$block_field_facts_24», «$block_field_facts_24$fuel»,
      «open_$block_field_facts_25», «$block_field_facts_25$fuel», «open_$block_field_facts_3»,
      «$block_field_facts_3$fuel», «open_$block_field_facts_36», «$block_field_facts_36$fuel»,
      «open_$block_field_facts_37», «$block_field_facts_37$fuel»] using cont

def entryTest (node : TypeNode) (bits answer : UInt64) : Prop :=
  if node.kind = namedTag then
    Stable (aliasesAt x 0 (spanLength x x.aliases) node bits) answer
  else if node.kind = functionTag then answer = bits ||| layout.external
  else if node.kind = tupleTag then
    Stable (childrenAt x 0 (spanLength x node.a) node.a bits) answer
  else answer = layout.external

def namedEntry : Nat := 3
def tupleEntry : Nat := 10
def terminalEntry : Nat := 5

theorem entry (t base : UInt32) (marks answer : UInt64)
    (decode : Decode x.q.arena t base marks)
    (check : entryTest x (receiver_type x.q.types base) (annotation_facts marks layout) answer) :
    Ready x t marks answer := by
  obtain ⟨minimum, agree⟩ := query_decode x.q decode
  have run (depth : Nat) (hp : minimum ≤ depth) (b : BaseResume) (a : MarkResume) :
      baseRun x.q depth b t = base ∧ markRun x.q depth a t = marks := by
    obtain ⟨extra, rfl⟩ := Nat.exists_eq_add_of_le hp
    obtain ⟨e, f⟩ := agree extra b a
    exact ⟨(Prod.mk.inj e).1, (Prod.mk.inj f).1⟩
  refine ⟨?_, minimum, fun depth hp a => (run depth hp (fun _ _ _ _ _ _ _ _ => t) a).2⟩
  unfold entryTest at check
  split at check
  · next named =>
      obtain ⟨rest, more⟩ := check
      refine ⟨max minimum rest + namedEntry, ?_⟩
      intro d fuel depth hd hf hp k b a
      unfold namedEntry at hd hf hp
      obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le' (show 1 ≤ d by omega)
      obtain ⟨fuel, rfl⟩ := Nat.exists_eq_add_of_le' (show namedEntry ≤ fuel by unfold namedEntry; omega)
      unfold namedEntry at hf
      obtain ⟨peel, ann⟩ := run depth (by omega) b a
      have cont := more d fuel depth (by omega) (by omega) (by omega) k b a
      unfold namedTag at named
      simpa [execute, aliasesAt, namedEntry, steps, Id.run, pure, apply_symbol, apply_bits,
        peel, ann, named, actual_layout, spanLength, «open_field_facts», «field_facts$fuel»,
        «open_$block_field_facts_0», «$block_field_facts_0$fuel», «open_$block_field_facts_1»,
          «$block_field_facts_1$fuel»] using cont
  next notNamed =>
    unfold namedTag at notNamed
    split at check
    · next fn =>
        refine ⟨minimum + terminalEntry, ?_⟩
        intro d fuel depth hd hf hp k b a
        unfold terminalEntry at hd hf hp
        obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le' (show 1 ≤ d by omega)
        obtain ⟨fuel, rfl⟩ := Nat.exists_eq_add_of_le' (show terminalEntry ≤ fuel by unfold terminalEntry; omega)
        obtain ⟨peel, ann⟩ := run depth (by omega) b a
        unfold functionTag at fn
        simp [execute, terminalEntry, steps, Id.run, pure, apply_symbol, apply_bits,
          peel, ann, fn, actual_layout, check, «open_field_facts», «field_facts$fuel»,
          «open_$block_field_facts_0», «$block_field_facts_0$fuel», «open_$block_field_facts_2»,
            «$block_field_facts_2$fuel», «open_$block_field_facts_27»,
            «$block_field_facts_27$fuel»] <;> constructor <;> rfl
    next notFn =>
      unfold functionTag at notFn
      split at check
      · next tuple =>
          obtain ⟨rest, more⟩ := check
          refine ⟨max minimum rest + tupleEntry, ?_⟩
          intro d fuel depth hd hf hp k b a
          unfold tupleEntry at hd hf hp
          obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le' (show 1 ≤ d by omega)
          obtain ⟨fuel, rfl⟩ := Nat.exists_eq_add_of_le' (show tupleEntry ≤ fuel by unfold tupleEntry; omega)
          unfold tupleEntry at hf
          obtain ⟨peel, ann⟩ := run depth (by omega) b a
          have cont := more d fuel depth (by omega) (by omega) (by omega) k b a
          unfold tupleTag at tuple
          simpa [execute, childrenAt, tupleEntry, steps, Id.run, pure, apply_symbol, apply_bits,
            peel, ann, tuple, actual_layout, spanLength, «open_field_facts», «field_facts$fuel»,
            «open_$block_field_facts_0», «$block_field_facts_0$fuel», «open_$block_field_facts_2»,
              «$block_field_facts_2$fuel», «open_$block_field_facts_28», «$block_field_facts_28$fuel»,
              «open_$block_field_facts_32», «$block_field_facts_32$fuel», «open_$block_field_facts_33»,
              «$block_field_facts_33$fuel», «open_$block_field_facts_29», «$block_field_facts_29$fuel»,
              «open_$block_field_facts_3», «$block_field_facts_3$fuel», «open_$block_field_facts_35»,
              «$block_field_facts_35$fuel», «open_$block_field_facts_37»,
              «$block_field_facts_37$fuel»] using cont
      next notTuple =>
        refine ⟨minimum + terminalEntry, ?_⟩
        intro d fuel depth hd hf hp k b a
        unfold terminalEntry at hd hf hp
        obtain ⟨d, rfl⟩ := Nat.exists_eq_add_of_le' (show 1 ≤ d by omega)
        obtain ⟨fuel, rfl⟩ := Nat.exists_eq_add_of_le' (show terminalEntry ≤ fuel by unfold terminalEntry; omega)
        obtain ⟨peel, _⟩ := run depth (by omega) b a
        unfold tupleTag at notTuple
        simp [execute, terminalEntry, steps, Id.run, pure, apply_symbol,
          peel, notNamed, notFn, notTuple, check, «open_field_facts», «field_facts$fuel»,
          «open_$block_field_facts_0», «$block_field_facts_0$fuel», «open_$block_field_facts_2»,
            «$block_field_facts_2$fuel», «open_$block_field_facts_28», «$block_field_facts_28$fuel»,
            «open_$block_field_facts_31», «$block_field_facts_31$fuel»] <;> constructor <;> rfl

theorem span_values (args : UInt32) :
    x.q.arena.values args =
      (List.range' 0 (spanLength x args).toNat).map (spanWord x args) := by
  have words (i : Nat) : spanWord x args i = x.q.arena.word args i.toUInt64 :=
    query_word x.q args i.toUInt64
  have spans : x.q.arena.lists args =
      x.q.lists[args.toNat]?.map (fun r => Span.mk r.first r.len) := rfl
  simp only [Arena.values, spans, spanLength, method_list_length]
  cases x.q.lists[args.toNat]? with
  | none => simp
  | some r =>
    apply List.ext_getElem
    · simp
    · intro i _ _
      simp [words]

theorem read_children (args : UInt32) (bits : UInt64) (rows : List FieldRead)
    (read : ∀ row ∈ rows, Ready x row.id row.declared row.bits)
    (ids : rows.map FieldRead.id = x.q.arena.values args) :
    Stable (childrenAt x 0 (spanLength x args) args bits) (accumulate rows bits) := by
  rw [span_values] at ids
  have len := congrArg List.length ids
  simp at len
  apply child_loop x args (spanLength x args) rows read
  · simp [len]
  · simpa only [len, UInt64.toNat_zero] using ids

def initial (node : TypeNode) (bits : UInt64) : UInt64 × Option UInt32 :=
  if node.kind = namedTag then
    if node.a ∈ binderNames x then (bits, none)
    else (bits ||| x.nominal node.a, if node.a = x.capsule then none else some node.b)
  else if node.kind = functionTag then (bits ||| layout.external, none)
  else if node.kind = tupleTag then (bits, some node.a)
  else (layout.external, none)

theorem route (node : TypeNode) (bits : UInt64) (rows : List FieldRead)
    (read : ∀ row ∈ rows, Ready x row.id row.declared row.bits)
    (ids : rows.map FieldRead.id =
      Vesper.ModalCorrespondence.childrenAt x.q.arena (initial x node bits).2) :
    entryTest x node bits (accumulate rows (initial x node bits).1) := by
  by_cases named : node.kind = namedTag
  · rw [entryTest, ite_eq_left named]
    apply named_scan x node named
    · intro hit
      simp [initial, named, hit, Vesper.ModalCorrespondence.childrenAt] at ids
      simp [initial, named, hit, ids, accumulate]
    · intro miss same
      rw [same] at miss
      simp [initial, named, miss, same, Vesper.ModalCorrespondence.childrenAt] at ids
      simp [initial, named, miss, same, ids, accumulate]
    · intro miss diff
      simp [initial, named, miss, diff, Vesper.ModalCorrespondence.childrenAt] at ids ⊢
      exact read_children x _ _ rows read ids
  by_cases fn : node.kind = functionTag
  · rw [fn] at named
    simp [initial, named, fn, Vesper.ModalCorrespondence.childrenAt] at ids
    simp [entryTest, initial, named, fn, ids, accumulate]
  by_cases tuple : node.kind = tupleTag
  · rw [tuple] at named fn
    simp [entryTest, initial, named, fn, tuple, Vesper.ModalCorrespondence.childrenAt] at ids ⊢
    exact read_children x _ _ rows read ids
  simp [initial, named, fn, tuple, Vesper.ModalCorrespondence.childrenAt] at ids
  simp [entryTest, initial, named, fn, tuple, ids, accumulate]

variable {n : Nat} (ds : Declarations n) (names : Symbols ds) (g : Table n)

def configured (q : QueryTables) (rows : Array GenericNode) (aliases params : UInt32) : Inputs :=
  ⟨q, rows, aliases, params, names.capsule,
    fun name => if name == q.missing then layout.external else (names.scan name).read g⟩

theorem start_exact (q : QueryTables) (rows : Array GenericNode) (aliases params : UInt32)
    (base : UInt32) (marks : UInt64) :
    let env := configured ds names g q rows aliases params
    initial env (receiver_type q.types base) (annotation_facts marks layout) =
      fieldStart q.arena ds names g (binderNames env) base marks := by
  simp [initial, fieldStart, QueryTables.arena, configured]

theorem traverse_run (q : QueryTables) (rows : Array GenericNode) (aliases params : UInt32)
    {t : UInt32} {marks bits : UInt64}
    (walk : Traverse q.arena ds names g (binderNames (configured ds names g q rows aliases params))
      t marks bits) : Ready (configured ds names g q rows aliases params) t marks bits := by
  induction walk with
  | @read id base marks children decode ids _ ih =>
    let env := configured ds names g q rows aliases params
    have exactStart := start_exact ds names g q rows aliases params base marks
    dsimp only at exactStart
    rw [← exactStart] at ids ⊢
    apply entry env id base marks _ decode
    exact route env _ _ children ih ids

theorem field_run (a : TypeArrays) (s : Store) (lits : Array Lit)
    (encoded : a.encodes s) (literal : s.literals = lits.toList.map Lit.bits)
    (rows : Array GenericNode) (aliases params : UInt32) {id : UInt32} {t : Ty}
    (lower : LowerType s names.spell id t) :
    let env := configured ds names g (queryRows a s lits) rows aliases params
    Ready env id t.annotation (fieldFacts ds ((binderNames env).map names.spell) g t) := by
  apply traverse_run
  rw [query_arena a s lits encoded literal]
  exact lowering_traversal s ds names g _ lower

theorem stable_unique {e : Execution} {v w : UInt64} (left : Stable e v) (right : Stable e w) :
    v = w := by
  obtain ⟨l, le⟩ := left
  obtain ⟨r, re⟩ := right
  let n := max l r
  let stop : Search := fun _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ => 0
  let k : Cut := ⟨fun _ _ _ _ _ _ _ _ _ _ _ _ => 0, stop, stop,
    fun _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ => 0⟩
  let b : BaseResume := fun _ _ _ _ _ _ _ _ => 0
  let a : MarkResume := fun _ _ _ _ _ _ _ _ _ => 0
  have first := le n n n (Nat.le_max_left _ _) (Nat.le_max_left _ _) (Nat.le_max_left _ _) k b a
  have second := re n n n (Nat.le_max_right _ _) (Nat.le_max_right _ _) (Nat.le_max_right _ _) k b a
  exact (Prod.mk.inj (first.symm.trans second)).1

theorem field_origins (a : TypeArrays) (s : Store) (lits : Array Lit)
    (encoded : a.encodes s) (literal : s.literals = lits.toList.map Lit.bits)
    (rows : Array GenericNode) (aliases params : UInt32) {id : UInt32} {t : Ty}
    (lower : LowerType s names.spell id t) {rounds : Nat} (ok : accepted ds rounds)
    (bit : Bit) (ordinary : bit ≠ invalid) :
    let env := configured ds names (sourceRun ds rounds) (queryRows a s lits) rows aliases params
    (∃ bits, Stable (execute env id) bits ∧ has bits bit = true) ↔
      typeOrigin ds ((binderNames env).map names.spell) t bit := by
  intro env
  have exactRun := (field_run ds names (sourceRun ds rounds) a s lits encoded literal
    rows aliases params lower).1
  rw [← type_paths ds ok _ t bit ordinary]
  constructor
  · rintro ⟨bits, execution, set⟩
    exact stable_unique execution exactRun ▸ set
  · intro set
    exact ⟨_, exactRun, set⟩

end
end Vesper.ModalCorrespondence.GraphRun
