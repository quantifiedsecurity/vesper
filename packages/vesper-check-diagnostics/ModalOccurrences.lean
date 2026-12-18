namespace Vesper.ModalCorrespondence

theorem occurrence_key_exact (words : Array UInt32) (atWord : UInt64) (absent : UInt32) :
    occurrence_key words atWord absent = words[atWord.toNat]?.getD absent := by
  simp [occurrence_key, Id.run, pure]
  cases words[atWord.toNat]? <;> rfl

theorem occurrence_range (hit : UInt64 → Bool) (start count : UInt32) :
    (first_match hit start.toUInt64 count.toUInt64 != start.toUInt64 + count.toUInt64) = true ↔
      ∃ i : Fin count.toNat, hit (start.toUInt64 + i.val.toUInt64) = true := by
  have x := start.toNat_lt
  have y := count.toNat_lt
  have fits : start.toUInt64.toNat + count.toUInt64.toNat < 2 ^ 64 := by simp; omega
  have exact := first_match_exact hit start.toUInt64 count.toUInt64 fits
  have narrow : (start.toUInt64 + count.toUInt64).toNat = start.toNat + count.toNat := by
    rw [UInt64.toNat_add, Nat.mod_eq_of_lt fits]
    simp
  simp only [UInt32.toNat_toUInt64] at exact
  rw [bne_iff_ne, Ne, ← UInt64.toNat_inj, exact, narrow]
  have within (i : Fin count.toNat) :
      (start.toUInt64 + i.val.toUInt64).toNat = start.toNat + i.val := by
    simp [UInt64.toNat_add]
    omega
  cases e : (List.range' start.toNat count.toNat).find? fun i => hit i.toUInt64 with
  | none =>
    simp only [Option.getD_none, not_true_eq_false, false_iff, not_exists]
    intro i yes
    have no := List.find?_eq_none.mp e (start.toNat + i.val) (by simp)
    apply no
    have eq : (start.toNat + i.val).toUInt64 = start.toUInt64 + i.val.toUInt64 := by
      apply UInt64.toNat_inj.mp
      rw [within]
      exact Nat.mod_eq_of_lt (by omega)
    rw [eq]
    exact yes
  | some j =>
    have mem := List.mem_of_find?_eq_some e
    simp at mem
    have chosen := List.find?_some e
    have diff : j ≠ start.toNat + count.toNat := by omega
    refine iff_of_true diff ⟨⟨j - start.toNat, by omega⟩, ?_⟩
    have eq : start.toUInt64 + (j - start.toNat).toUInt64 = j.toUInt64 := by
      apply UInt64.toNat_inj.mp
      rw [within ⟨_, by omega⟩]
      simp
      omega
    exact eq.symm ▸ chosen

def mentionRange (lists : Array ListRef) (child : UInt64 → Bool) (id : UInt32) : Bool :=
  match lists[id.toNat]? with
  | none => false
  | some span =>
    first_match child span.first.toUInt64 span.len.toUInt64 != span.first.toUInt64 + span.len.toUInt64

theorem emitted_occurrence (types : Array TypeNode) (lists : Array ListRef)
    (child : UInt64 → Bool) (id key capsule : UInt32) :
    occurrence types lists child id key capsule namedTag tupleTag =
      match types[id.toNat]? with
      | none => false
      | some t =>
        if t.kind == namedTag then
          if t.a == key then true
          else if t.a == capsule then false else mentionRange lists child t.b
        else if t.kind == tupleTag then mentionRange lists child t.a
        else false := by
  have wide (i : UInt32) : UInt64.ofInt ↑i.toNat = i.toUInt64 := by
    apply UInt64.toNat_inj.mp
    have small := i.toNat_lt
    simp [UInt64.ofInt]
    omega
  have empty : first_match child 0 0 = 0 := by rw [first_match]; rfl
  simp [occurrence, occurrence_window, Id.run, pure, wide, mentionRange]
  cases types[id.toNat]? with
  | none => simp [empty]
  | some t =>
    have ne : namedTag ≠ tupleTag := by decide
    by_cases n : t.kind = namedTag
    · by_cases same : t.a = key <;> by_cases sealed : t.a = capsule <;>
        cases e : lists[t.b.toNat]? <;> simp_all
    · by_cases tuple : t.kind = tupleTag <;> cases e : lists[t.a.toNat]? <;> simp_all

structure TypeArrays where
  types : Array TypeNode
  lists : Array ListRef
  words : Array UInt32

structure TypeArrays.encodes (a : TypeArrays) (s : Store) : Prop where
  fields : s.types = a.types.toList.map fun t => ⟨t.kind, t.a, t.b⟩
  spans : s.lists = a.lists.toList.map fun r => ⟨r.first, r.len⟩
  pool : s.pool = a.words.toList

def TypeArrays.check (a : TypeArrays) (s : Store) (next : UInt32 → Bool) (i : UInt64) :=
  next (occurrence_key a.words i s.absent)

theorem mention_range_exact {a : TypeArrays} {s : Store} (h : a.encodes s)
    (next : UInt32 → Bool) (id : UInt32) :
    mentionRange a.lists (a.check s next) id = true ↔
      ∃ child ∈ s.arena.values id, next child = true := by
  have rows : s.arena.lists id =
      a.lists[id.toNat]?.map (fun span => ⟨span.first, span.len⟩) := by
    simp [Store.arena, h.spans]
  simp only [mentionRange, Arena.values, rows]
  cases e : a.lists[id.toNat]? with
  | none => simp
  | some span =>
    simp only [Option.map_some, occurrence_range, List.mem_ofFn]
    simp [TypeArrays.check, occurrence_key_exact, Arena.word, e, Store.arena, h.pool, h.spans]
    grind

def probeNode (a : TypeArrays) (s : Store) (next : UInt32 → Bool)
    (id key capsule : UInt32) :=
  occurrence a.types a.lists (a.check s next) id key capsule namedTag tupleTag

theorem probe_exact {n : Nat} {a : TypeArrays} {s : Store} (h : a.encodes s)
    (ds : Declarations n) (names : Symbols ds) (g : Table n)
    (next : UInt32 → Bool) (id key : UInt32) (marks : UInt64) :
    probeNode a s next id key names.capsule = true ↔
      matchName s.arena id key ∨
      ∃ child ∈ childrenAt s.arena (fieldStart s.arena ds names g [] id marks).2,
        next child = true := by
  have row : s.node id =
      (a.types[id.toNat]?.map (fun t => TypeRow.mk t.kind t.a t.b)).getD ⟨0, 0, 0⟩ := by
    simp [Store.node, h.fields]
  have ne : namedTag ≠ tupleTag := by decide
  have fe : tupleTag ≠ functionTag := by decide
  simp only [probeNode, emitted_occurrence, matchName, fieldStart, Store.arena, row]
  cases a.types[id.toNat]? with
  | none => simp [childrenAt, namedTag, tupleTag, functionTag]
  | some t =>
    by_cases named : t.kind = namedTag
    · by_cases same : t.a = key
      · simp [named, same]
      · by_cases sealed : t.a = names.capsule
        · subst_vars
          simp_all [childrenAt]
        · simp [named, same, sealed, childrenAt, mention_range_exact h, Store.arena]
    · by_cases tuple : t.kind = tupleTag
      · simp [tuple, Ne.symm ne, fe, childrenAt, mention_range_exact h, Store.arena]
      · by_cases fn : t.kind = functionTag <;> simp_all [childrenAt]

/-- Recursive execution of mentions. The callback is constrained on
every exposed child, including those skipped by early success. The
final answer is determined by the extracted scan, without a hypothesis
about the existence of a path or the truth of a type-level result. -/
inductive Visits {n : Nat} (a : TypeArrays) (s : Store) (ds : Declarations n)
    (names : Symbols ds) (g : Table n) (key : UInt32) : UInt32 → Bool → Prop where
  | step {id base marks} (next : UInt32 → Bool) :
      Decode s.arena id base marks →
      (∀ child ∈ childrenAt s.arena (fieldStart s.arena ds names g [] base marks).2,
        Visits a s ds names g key child (next child)) →
      Visits a s ds names g key id (probeNode a s next base key names.capsule)

variable {n : Nat} {a : TypeArrays} {s : Store} {ds : Declarations n}
  {names : Symbols ds} {g : Table n} {id key : UInt32} {answer : Bool}

theorem visits_exact (h : a.encodes s) (ev : Visits a s ds names g key id answer) :
    answer = true ↔ Occurs s.arena ds names g key id := by
  induction ev with
  | @step id base marks next dec _ ih =>
    rw [probe_exact h ds names g next base key marks]
    constructor
    · rintro (root | ⟨child, mem, yes⟩)
      · exact .root dec root
      · exact .child dec mem ((ih child mem).mp yes)
    · intro visit
      cases visit with
      | root d hit =>
        obtain ⟨rfl, rfl⟩ := decode_unique d dec
        exact .inl hit
      | child d mem nested =>
        obtain ⟨rfl, rfl⟩ := decode_unique d dec
        exact .inr ⟨_, mem, (ih _ mem).mpr nested⟩

theorem visits_total (h : a.encodes s) (ds : Declarations n) (names : Symbols ds) (g : Table n)
    (key : UInt32) {t : Ty} (lower : LowerType s names.spell id t) :
    ∃ answer, Visits a s ds names g key id answer := by
  classical
  have walk := lowering_traversal s ds names g [] lower
  clear lower
  generalize t.annotation = marks, fieldFacts ds (List.map names.spell []) g t = bits at walk
  induction walk with
  | read rows dec positions _ ih =>
    let next := fun child => decide (Occurs s.arena ds names g key child)
    refine ⟨_, .step next dec ?_⟩
    intro child mem
    rw [← positions] at mem
    obtain ⟨row, found, rfl⟩ := List.mem_map.mp mem
    obtain ⟨answer, ev⟩ := ih row found
    have eq : next row.id = answer := by
      apply Bool.eq_iff_iff.mpr
      rw [visits_exact h ev]
      simp [next]
    rw [eq]
    exact ev

theorem visits_unique (h : a.encodes s) {other : Bool}
    (ev : Visits a s ds names g key id answer) (ev' : Visits a s ds names g key id other) :
    answer = other :=
  Bool.eq_iff_iff.mpr ((visits_exact h ev).trans (visits_exact h ev').symm)

theorem occurrence_answer (h : a.encodes s) (ds : Declarations n) (names : Symbols ds)
    (g : Table n) (key : UInt32) {t : Ty} (lower : LowerType s names.spell id t) :
    Visits a s ds names g key id (t.mentions (names.spell key)) := by
  obtain ⟨result, ev⟩ := visits_total h ds names g key lower
  have eq := Bool.eq_iff_iff.mpr ((visits_exact h ev).trans
    (lowering_mentions s ds names g key lower))
  rw [← eq]
  exact ev

theorem occurrence_crossing (choose : ChooseResult) (h : a.encodes s) (ds : Declarations n) (names : Symbols ds)
    (g : Table n) (args : List (UInt32 × Value)) (formals : List UInt32)
    (ret : UInt32) (mentions : UInt32 → UInt32 → Bool) (root : UInt32 → UInt32)
    (source : UInt32 → Ty)
    (lower : ∀ id ∈ ret :: args.map Prod.fst, LowerType s names.spell id (source id))
    (checked : ∀ id ∈ ret :: args.map Prod.fst, ∀ key ∈ formals,
      Visits a s ds names g key id (mentions id key))
    (initial : Value) (required formal : UInt64) (moved exclusive : Bool) :
    let steps := args.flatMap (binderSteps formals ret mentions root)
    let carries := fun a => has initial.bits (restriction a) = true ∨
      ∃ arg ∈ args, ∃ key ∈ formals, (source arg.1).mentions (names.spell key) = true ∧
        (source ret).mentions (names.spell key) = true ∧ has arg.2.bits (restriction a) = true
    callRejected (steps.foldl (applyStep choose) (initial, false)).1.bits required formal moved exclusive = true ↔
      (moved = true ∧ carries .order ∧
        ¬ (has formal (restriction .order) = true ∨ has required (restriction .order) = true)) ∨
      (malformedUsage required = true ∨ ∃ a, has required (positive a) = true ∧
        (carries a ∨ has required (restriction a) = true)) ∨
      (exclusive = true ∧ carries .contention) := by
  exact generic_crossing choose s ds names g args formals ret mentions root source lower
    (fun i mem k bound => visits_exact h (checked i mem k bound))
    initial required formal moved exclusive

end Vesper.ModalCorrespondence

namespace Vesper.ModalCorrespondence

theorem source_bits (v : Value) (supplied : UInt64) :
    generic_source v supplied layout = { v with bits := v.bits ||| (supplied &&& axisMask) } := by
  rfl

def explicitValue (v : Value) (direct : Bool) (supplied : Option UInt64) :=
  match supplied with
  | none => v
  | some bits => if direct then generic_source v bits layout else v

theorem explicit_axis (v : Value) (direct : Bool) (supplied : Option UInt64) (a : Axis) :
    has (explicitValue v direct supplied).bits (restriction a) = true ↔
      has v.bits (restriction a) = true ∨
        direct = true ∧ ∃ bits, supplied = some bits ∧ has bits (restriction a) = true := by
  have mask : has axisMask (restriction a) = true := by cases a <;> decide
  cases supplied <;> cases direct <;> simp [explicitValue, source_bits, has] at mask ⊢
  simp [mask]

def explicitRows (formals : List UInt32) (supplied : List UInt64) (ret : UInt32)
    (mentions : UInt32 → UInt32 → Bool) (root : UInt32 → UInt32) (arg : UInt32 × Value) :=
  List.ofFn fun j : Fin formals.length =>
    let key := formals[j]
    let input := mentions arg.1 key
    let output := input && mentions ret key
    let direct := output && root ret == key && root arg.1 == key
    GenericStep.mk (explicitValue arg.2 direct supplied[j.val]?) input output direct

theorem explicit_sources (choose : ChooseResult) (args : List (UInt32 × Value))
    (formals : List UInt32) (supplied : List UInt64) (ret : UInt32)
    (mentions : UInt32 → UInt32 → Bool) (root : UInt32 → UInt32) (initial : Value) (a : Axis) :
    has ((args.flatMap (explicitRows formals supplied ret mentions root)).foldl (applyStep choose)
        (initial, false)).1.bits (restriction a) = true ↔
      has initial.bits (restriction a) = true ∨
      ∃ arg ∈ args, ∃ j : Fin formals.length, let key := formals[j]
        mentions arg.1 key = true ∧ mentions ret key = true ∧
          (has arg.2.bits (restriction a) = true ∨
            root ret = key ∧ root arg.1 = key ∧
            ∃ bits, supplied[j.val]? = some bits ∧ has bits (restriction a) = true) := by
  rw [generic_steps]
  apply or_congr_right
  simp only [explicitRows, List.mem_flatMap, List.mem_ofFn]
  constructor
  · rintro ⟨step, ⟨arg, mem, j, rfl⟩, input, output, bits⟩
    refine ⟨arg, mem, j, ?_⟩
    simp only [explicit_axis, Bool.and_eq_true, beq_iff_eq] at input output bits
    grind
  · rintro ⟨arg, mem, j, input, output, bits⟩
    refine ⟨_, ⟨arg, mem, j, rfl⟩, ?_⟩
    simp only [explicit_axis, Bool.and_eq_true, beq_iff_eq]
    grind

theorem explicit_crossing {n : Nat} {a : TypeArrays} {s : Store} (choose : ChooseResult) (h : a.encodes s)
    (ds : Declarations n) (names : Symbols ds)
    (g : Table n) (args : List (UInt32 × Value)) (formals : List UInt32) (supplied : List UInt64)
    (ret : UInt32) (mentions : UInt32 → UInt32 → Bool) (root : UInt32 → UInt32)
    (source : UInt32 → Ty)
    (lower : ∀ id ∈ ret :: args.map Prod.fst, LowerType s names.spell id (source id))
    (checked : ∀ id ∈ ret :: args.map Prod.fst, ∀ key ∈ formals,
      Visits a s ds names g key id (mentions id key))
    (initial : Value) (required formal : UInt64) (moved exclusive : Bool) :
    let steps := args.flatMap (explicitRows formals supplied ret mentions root)
    let carries := fun a => has initial.bits (restriction a) = true ∨
      ∃ arg ∈ args, ∃ j : Fin formals.length, let key := formals[j]
        (source arg.1).mentions (names.spell key) = true ∧ (source ret).mentions (names.spell key) = true ∧
          (has arg.2.bits (restriction a) = true ∨
            root ret = key ∧ root arg.1 = key ∧
            ∃ bits, supplied[j.val]? = some bits ∧ has bits (restriction a) = true)
    callRejected (steps.foldl (applyStep choose) (initial, false)).1.bits required formal moved exclusive = true ↔
      (moved = true ∧ carries .order ∧
        ¬ (has formal (restriction .order) = true ∨ has required (restriction .order) = true)) ∨
      (malformedUsage required = true ∨ ∃ a, has required (positive a) = true ∧
        (carries a ∨ has required (restriction a) = true)) ∨
      (exclusive = true ∧ carries .contention) := by
  have transfer (axis : Axis) :
    has ((args.flatMap (explicitRows formals supplied ret mentions root)).foldl
      (applyStep choose) (initial, false)).1.bits (restriction axis) = true ↔
      has initial.bits (restriction axis) = true ∨
      ∃ arg ∈ args, ∃ j : Fin formals.length, let key := formals[j]
        (source arg.1).mentions (names.spell key) = true ∧ (source ret).mentions (names.spell key) = true ∧
          (has arg.2.bits (restriction axis) = true ∨
            root ret = key ∧ root arg.1 = key ∧
            ∃ bits, supplied[j.val]? = some bits ∧ has bits (restriction axis) = true) := by
    rw [explicit_sources]
    apply or_congr_right
    refine exists_congr fun arg => and_congr_right fun mem => ?_
    refine exists_congr fun j => ?_
    have eq (i : UInt32) (listed : i ∈ ret :: args.map Prod.fst) :=
      visits_unique h (checked i listed formals[j] (List.getElem_mem j.isLt))
        (occurrence_answer h ds names g formals[j] (lower i listed))
    dsimp only
    rw [eq ret (by simp), eq arg.1 (by simp; exact .inr ⟨arg.2, mem⟩)]
  simp only [emitted_guards, emitted_conflict, conflict_iff, transfer]

end Vesper.ModalCorrespondence

namespace Vesper.ModalCorrespondence

def scopedOrigin {n : Nat} (ds : Declarations n) (caller : List String)
    (actual : Ty) (extra : UInt64) (a : Axis) :=
  typeOrigin ds caller actual (restriction a) ∨ has extra (restriction a) = true

/-- The order check sees the scoped formal, including EXTERNAL for an
exposed parameter. The concrete default mask uses the unscoped formal. -/
theorem scoped_origins {n : Nat} (ds : Declarations n) {k : Nat} (ok : accepted ds k)
    (caller params : List String) (actual formal : Ty)
    (extra required : UInt64) (exposed moved exclusive : Bool) :
    let scopeBits := fieldFacts ds params (sourceRun ds k) formal
    callRejected (fieldFacts ds caller (sourceRun ds k) actual ||| extra) required
      (if exposed then scopeBits ||| layout.external else scopeBits) moved exclusive = true ↔
      (moved = true ∧ scopedOrigin ds caller actual extra .order ∧
        ¬ (typeOrigin ds params formal (restriction .order) ∨ has required (restriction .order) = true)) ∨
      (malformedUsage required = true ∨ ∃ a, has required (positive a) = true ∧
        (scopedOrigin ds caller actual extra a ∨ has required (restriction a) = true)) ∨
      (exclusive = true ∧ scopedOrigin ds caller actual extra .contention) := by
  have unmarked : has layout.external (restriction .order) = false := by decide
  cases exposed <;> simp only [emitted_guards, emitted_conflict, conflict_iff, has_union,
    axis_paths ds ok, scopedOrigin, unmarked, Bool.false_eq_true, or_false, ite_true, ite_false]

def checkScopedCall {n : Nat} (rows : TypeArrays) (s : BoundStore) (ids : List UInt32)
    (ds : Declarations n) (names : Symbols ds) (g : Table n)
    (owner : UInt32) (caller params : List UInt32)
    (actualId formalId : UInt32) (infer : UInt8)
    (extra : UInt64) (moved exclusive : Bool) :=
  ∃ aAnn aBits fAnn fBits scopeBits, ∃ occurs : UInt32 → Bool,
    (∀ name, Visits rows s.types ds names g name formalId (occurs name)) ∧
    Traverse s.types.arena ds names g caller actualId aAnn aBits ∧
    Traverse s.types.arena ds names g [] formalId fAnn fBits ∧
    Traverse s.types.arena ds names g params formalId fAnn scopeBits ∧
    callRejected (aBits ||| extra)
      (readRequired s.table ids owner params occurs formalId infer fAnn fBits)
      (if params.any occurs then scopeBits ||| layout.external else scopeBits) moved exclusive = true

theorem scoped_call (s : BoundStore) (rows : TypeArrays) (encoded : rows.encodes s.types)
    (ids : List UInt32)
    (adts : List Aggregate) (aliases : List Alias)
    {k : Nat} (ok : (s.table.source ids adts aliases).accepts k)
    (names : Symbols (s.table.source ids adts aliases).declarations)
    (same : names.spell = s.spell)
    (owner : UInt32) (caller params : List UInt32) {actual formal : Ty} {actualId formalId : UInt32}
    (a : LowerType s.types names.spell actualId actual)
    (f : LowerType s.types names.spell formalId formal)
    (infer : UInt8) (extra : UInt64) (moved exclusive : Bool) :
    let u := s.table.source ids adts aliases
    let ds := u.declarations
    let g := sourceRun ds k
    let used := params.filter (fun name => formal.mentions (names.spell name))
    let need := if used = [] ∧ formalId ≠ s.types.absent ∧
        s.types.arena.kind formalId ≠ infer then
          formal.annotation ||| defaults (fieldFacts ds [] g formal)
      else formal.annotation ||| annotations (used.flatMap (fun name =>
        u.bound (names.spell owner) (names.spell name)))
    checkScopedCall rows s ids ds names g owner caller params actualId formalId infer extra moved exclusive ↔
      (moved = true ∧ scopedOrigin ds (caller.map names.spell) actual extra .order ∧
        ¬ (typeOrigin ds (params.map names.spell) formal (restriction .order) ∨ has need (restriction .order) = true)) ∨
      (malformedUsage need = true ∨ ∃ axis, has need (positive axis) = true ∧
        (scopedOrigin ds (caller.map names.spell) actual extra axis ∨ has need (restriction axis) = true)) ∨
      (exclusive = true ∧ scopedOrigin ds (caller.map names.spell) actual extra .contention) := by
  let ds := (s.table.source ids adts aliases).declarations
  let g := sourceRun ds k
  let found := fun key => formal.mentions (names.spell key)
  have proof (name : UInt32) := occurrence_answer encoded ds names g name f
  have done (occurs : UInt32 → Bool) :
      (∀ name, Visits rows s.types ds names g name formalId (occurs name)) ↔ occurs = found := by
    constructor
    · exact fun ev => funext fun name => visits_unique encoded (ev name) (proof name)
    · rintro rfl
      exact proof
  have required : readRequired s.table ids owner params found formalId infer formal.annotation
      (fieldFacts ds [] g formal) =
      s.table.required ids owner params formal formalId infer (fieldFacts ds [] g formal) := by
    simp only [readRequired, BoundArena.required, found, same]
    rfl
  have bridge := scoped_origins ds ok.2 (caller.map names.spell) (params.map names.spell)
    actual formal extra (s.table.required ids owner params formal formalId infer
      (fieldFacts ds [] g formal)) (params.any found) moved exclusive
  rw [demand_selection s.table s.intern ids adts aliases] at bridge
  dsimp only
  simp only [checkScopedCall, traversal_iff _ _ names _ caller a,
    traversal_iff _ _ names _ [] f, traversal_iff _ _ names _ params f, List.map_nil]
  have spell : s.table.spell = names.spell := same.symm
  rw [spell] at bridge
  constructor
  · rintro ⟨_, _, _, _, _, occurs, ev, ⟨rfl, rfl⟩, ⟨rfl, rfl⟩, ⟨_, rfl⟩, rejected⟩
    have eq := (done occurs).mp ev
    subst occurs
    rw [required, demand_selection s.table s.intern ids adts aliases, spell] at rejected
    exact bridge.mp rejected
  · intro rejected
    refine ⟨_, _, _, _, _, found, proof, ⟨rfl, rfl⟩, ⟨rfl, rfl⟩, ⟨rfl, rfl⟩, ?_⟩
    rw [required, demand_selection s.table s.intern ids adts aliases, spell]
    exact bridge.mpr rejected

end Vesper.ModalCorrespondence
