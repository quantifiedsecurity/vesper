namespace Vesper

theorem test_table_names_are_exact (name : String) :
    is_test_table_name name = true ↔
      name = "dev-dependencies" ∨ name = "test-sandbox" ∨
      name = "test-containers" ∨ name = "test-artifacts" := by
  simp [is_test_table_name]
  split <;> simp_all

theorem omitted_fields_are_exact (root table : Bool) (name : String) :
    omit_unknown_field root table name = true ↔
      root = true ∧ table = true ∧ (name = "dev-dependencies" ∨ name = "test-sandbox" ∨
      name = "test-containers" ∨ name = "test-artifacts") := by
  cases root <;> cases table <;> simp [omit_unknown_field, test_table_names_are_exact]

-- A skipped entry preserves the entire decoder state, including output and errors.
-- The suffix can contain any production fields and can use any decoding transition.
theorem omitted_entry_preserves_fold {Entry State : Type} (root table : Entry → Bool)
    (name : Entry → String) (decode : State → Entry → State) (initial : State)
    (before after : List Entry) (entry : Entry)
    (skip : omit_unknown_field (root entry) (table entry) (name entry) = true) :
    let step := fun state item =>
      if omit_unknown_field (root item) (table item) (name item) then state else decode state item
    (before ++ entry :: after).foldl step initial = (before ++ after).foldl step initial := by
  simp [List.foldl_append, skip]

namespace LoomProjection

-- The parser resolves quoting, dotted keys and table headers before the
-- struct decoder sees an entry. Keep the entire subtree as payload, so the
-- argument applies to nested dependency maps, features and unknown fields.
inductive Kind where
  | table | inlineTable | other

structure Field (Value : Type) where
  name : String
  kind : Kind
  value : Value

variable {Value State : Type}

def tableValue : Kind → Bool
  | .table | .inlineTable => true
  | .other => false

-- Independent description of the edit boundary. A scalar at a reserved
-- key, a similarly named field or a nested production field cannot vanish.
def keep (f : Field Value) : Bool :=
  !(tableValue f.kind &&
    (f.name == "dev-dependencies" || f.name == "test-sandbox" ||
      f.name == "test-containers" || f.name == "test-artifacts"))

theorem keep_exact (f : Field Value) :
    keep f = !omit_unknown_field true (tableValue f.kind) f.name := by
  unfold keep
  apply congrArg Bool.not
  apply Bool.eq_iff_iff.mpr
  simp [omitted_fields_are_exact, or_assoc]

-- The left side runs the extracted guard during decoding, the right side
-- uses the ordinary schema decoder on the production document alone.
def step (decode : State → Field Value → State) (s : State) (f : Field Value) : State :=
  if omit_unknown_field true (tableValue f.kind) f.name then s else decode s f

theorem whole_document (fields : List (Field Value))
    (decode : State → Field Value → State) (initial : State) :
    fields.foldl (step decode) initial = (fields.filter keep).foldl decode initial := by
  induction fields generalizing initial with
  | nil => rfl
  | cons f fs ih =>
    rw [List.foldl_cons, ih, List.filter_cons, keep_exact]
    cases h : omit_unknown_field true (tableValue f.kind) f.name <;> simp [step, h]

-- Edits to a successfully parsed TOML document. These constructors specify
-- exactly which subtrees may be inserted, deleted or replaced. Unrelated
-- entries retain their relative order, names, kinds and complete values.
inductive TestTable : Field Value → Prop where
  | dev (v k) : tableValue k → TestTable ⟨"dev-dependencies", k, v⟩
  | sandbox (v k) : tableValue k → TestTable ⟨"test-sandbox", k, v⟩
  | containers (v k) : tableValue k → TestTable ⟨"test-containers", k, v⟩
  | artifacts (v k) : tableValue k → TestTable ⟨"test-artifacts", k, v⟩

inductive TestEdit : List (Field Value) → List (Field Value) → Prop where
  | done : TestEdit [] []
  | same {a b} (f) : TestEdit a b → TestEdit (f :: a) (f :: b)
  | insert {a b f} : TestTable f → TestEdit a b → TestEdit a (f :: b)
  | delete {a b f} : TestTable f → TestEdit a b → TestEdit (f :: a) b

theorem test_edit_erases {a b : List (Field Value)} (edit : TestEdit a b) :
    a.filter keep = b.filter keep := by
  have skip {f : Field Value} (h : TestTable f) : keep f = false := by
    cases h <;> simp_all [keep]
  induction edit with
  | done => rfl
  | same f _ ih => simp only [List.filter_cons, ih]
  | insert h _ ih | delete h _ ih => simp [skip h, ih]

-- As in solve.ves, a reachable package starts with its declared ceiling
-- and enabled feature effects. Only enabled optional dependencies contribute.
-- Propagate along all active dependencies, including cycles. Every round
-- is covered, so the result does not depend on a chosen termination bound.
abbrev Caps := String → String → Prop
structure Graph where
  ceiling : Caps
  enabled : String → String → Prop
  featureEffect : String → String → String → Prop
  requiredDep : String → String → Prop
  optionalDep : String → String → String → Prop
  budget : String → String → String → Prop
  forbidForeign : String → Prop
  foreign : String → Prop

def Graph.direct (g : Graph) : Caps :=
  fun pkg cap => g.ceiling pkg cap ∨ ∃ f, g.enabled pkg f ∧ g.featureEffect pkg f cap

def Graph.edge (g : Graph) (pkg dep : String) : Prop :=
  g.requiredDep pkg dep ∨ ∃ f, g.enabled pkg f ∧ g.optionalDep pkg f dep

def propagate (g : Graph) (required : Caps) : Caps :=
  fun pkg cap => required pkg cap ∨ ∃ dep, g.edge pkg dep ∧ required dep cap

noncomputable def rounds (g : Graph) (n : Nat) : Caps :=
  Nat.rec (motive := fun _ => Caps) g.direct (fun _ prev => propagate g prev) n

def effective (g : Graph) : Caps :=
  fun pkg cap => ∃ n, rounds g n pkg cap

def accepted (g : Graph) : Prop :=
  (∀ pkg cap, effective g pkg cap → g.ceiling pkg cap) ∧
  (∀ pkg cap, effective g pkg cap → g.forbidForeign pkg → ¬ g.foreign cap) ∧
  (∀ pkg dep cap, g.edge pkg dep → effective g dep cap → g.budget pkg dep cap)

-- A published capability needs a production source at the end of an
-- active dependency path.
inductive Origin (g : Graph) (cap : String) : String → Prop where
  | direct (pkg) : g.direct pkg cap → Origin g cap pkg
  | dependency (pkg dep) : g.edge pkg dep → Origin g cap dep → Origin g cap pkg

theorem effective_has_origin (g : Graph) (pkg cap : String)
    (h : effective g pkg cap) : Origin g cap pkg := by
  obtain ⟨count, h⟩ := h
  induction count generalizing pkg with
  | zero => exact .direct pkg h
  | succ n ih =>
    change propagate g (rounds g n) pkg cap at h
    rcases h with here | ⟨dep, edge, there⟩
    · exact ih pkg here
    · exact .dependency pkg dep edge (ih dep there)

theorem effective_iff_origin (g : Graph) (pkg cap : String) :
    effective g pkg cap ↔ Origin g cap pkg := by
  refine ⟨effective_has_origin g pkg cap, ?_⟩
  intro h
  induction h with
  | direct p h => exact ⟨0, h⟩
  | dependency p d edge _ ih =>
    obtain ⟨n, h⟩ := ih
    exact ⟨n + 1, Or.inr ⟨d, edge, h⟩⟩

theorem accepted_projection_exact (g : Graph) (valid : accepted g) (pkg cap : String) :
    (effective g pkg cap ↔ g.ceiling pkg cap) ∧
    (effective g pkg cap → g.forbidForeign pkg → ¬ g.foreign cap) ∧
    (∀ dep, g.edge pkg dep → effective g dep cap → g.budget pkg dep cap) := by
  exact ⟨⟨valid.1 pkg cap, fun h => ⟨0, Or.inl h⟩⟩, valid.2.1 pkg cap,
    fun dep => valid.2.2 pkg dep cap⟩

-- Correspondence to solve.ves. One predecessor visit updates the parent's
-- entire Boolean row. Repeated visits, cycles and arbitrary order are legal.
abbrev Rows := String → String → Bool

theorem missing_capability_exact (required present : Bool) :
    missing_capability required present = true ↔ required = true ∧ present = false := by
  cases required <;> cases present <;> decide

def visit (rows : Rows) (parent child : String) : Rows :=
  fun p c => rows p c || (p == parent && missing_capability (rows child c) (rows p c))

inductive Worklist (g : Graph) : Rows → Prop where
  | seed (r) : (∀ p c, r p c = true ↔ g.direct p c) → Worklist g r
  | edge {r p d} : Worklist g r → g.edge p d → Worklist g (visit r p d)

def quiescent (g : Graph) (r : Rows) : Prop :=
  ∀ p d c, g.edge p d → missing_capability (r d c) (r p c) = false

theorem worklist_bounds {g : Graph} {r : Rows} (built : Worklist g r) (p c : String) :
    (g.direct p c → r p c = true) ∧ (r p c = true → Origin g c p) := by
  induction built generalizing p with
  | seed r start => exact ⟨(start p c).mpr, fun h => .direct p ((start p c).mp h)⟩
  | @edge before parent child _ active ih =>
    constructor
    · intro direct
      simp [visit, (ih p).1 direct]
    · intro present
      simp only [visit, missing_capability_exact, Bool.or_eq_true, Bool.and_eq_true,
        beq_iff_eq] at present
      rcases present with here | ⟨rfl, there, _⟩
      · exact (ih p).2 here
      · exact .dependency _ child active ((ih child).2 there)

theorem committed_row_exact {g : Graph} {r : Rows}
    (built : Worklist g r) (done : quiescent g r) (p c : String) :
    r p c = true ↔ effective g p c := by
  rw [effective_iff_origin]
  refine ⟨(worklist_bounds built p c).2, ?_⟩
  intro h
  induction h with
  | direct p direct => exact (worklist_bounds built p c).1 direct
  | dependency parent dep active _ ih =>
    simpa [missing_capability, ih] using done parent dep c active

theorem checked_budget_exact {g : Graph} {r : Rows}
    (built : Worklist g r) (done : quiescent g r) (p c : String) (allowed : Bool) :
    missing_capability (r p c) allowed = false ↔ (effective g p c → allowed = true) := by
  rw [← committed_row_exact built done]
  cases r p c <;> cases allowed <;> decide

-- Parsing and schema decoding can reject. No rejected document is
-- interpreted as a manifest with an empty capability set.
def project (parse : Array UInt8 → Option (List (Field Value)))
    (decode : State → Field Value → State) (initial : State) (resolve : State → Option Graph)
    (source : Array UInt8) : Option Graph :=
  (parse source).bind fun fields => resolve (fields.foldl (step decode) initial)

-- The syntax premise is about parsed TOML entries, not projections,
-- solver results, capabilities or acceptance. Test tables may occur in
-- any position and have arbitrary new contents. The same decoder and
-- resolver are used for both inputs.
theorem dev_sandbox_preserves_published_capabilities
    (parse : Array UInt8 → Option (List (Field Value)))
    (decode : State → Field Value → State) (initial : State) (resolve : State → Option Graph)
    (before after : Array UInt8)
    (aFields bFields : List (Field Value))
    (left : parse before = some aFields) (right : parse after = some bFields)
    (edit : TestEdit aFields bFields) :
    let a := project parse decode initial resolve before
    let b := project parse decode initial resolve after
    a = b ∧ a.map effective = b.map effective ∧ a.map accepted = b.map accepted := by
  have same : project parse decode initial resolve before =
      project parse decode initial resolve after := by
    simp only [project, left, right, Option.bind_some, whole_document, test_edit_erases edit]
  simp only [same, and_self]

theorem projected_capabilities_confined
    (parse : Array UInt8 → Option (List (Field Value)))
    (decode : State → Field Value → State) (initial : State) (resolve : State → Option Graph)
    (source : Array UInt8) (fields : List (Field Value)) (parsed : parse source = some fields)
    (g : Graph) (built : project parse decode initial resolve source = some g)
    (valid : accepted g) (pkg cap : String) (published : effective g pkg cap) :
    resolve ((fields.filter keep).foldl decode initial) = some g ∧
      g.ceiling pkg cap ∧ Origin g cap pkg := by
  exact ⟨by simpa [project, parsed, whole_document] using built,
      valid.1 pkg cap published, effective_has_origin g pkg cap published⟩

-- Allow two different worklist schedules. Equality is of actual output bits.
theorem published_rows_equal
    (parse : Array UInt8 → Option (List (Field Value)))
    (decode : State → Field Value → State) (initial : State) (resolve : State → Option Graph)
    {before after : Array UInt8} {a b : List (Field Value)}
    (left : parse before = some a) (right : parse after = some b) (edit : TestEdit a b)
    {g h : Graph} (first : project parse decode initial resolve before = some g)
    (second : project parse decode initial resolve after = some h)
    {r s : Rows} (ran : Worklist g r) (finished : quiescent g r)
    (reran : Worklist h s) (settled : quiescent h s) : r = s := by
  have same := (dev_sandbox_preserves_published_capabilities parse decode initial resolve
    before after a b left right edit).1
  rw [first, second] at same
  cases Option.some.inj same
  funext p c
  exact Bool.eq_iff_iff.mpr ((committed_row_exact ran finished p c).trans
    (committed_row_exact reran settled p c).symm)

-- The solver queues all reachable nodes, visits their predecessors, and
-- adds a predecessor only on row growth. Treat one predecessor update as
-- one step. Retiring a child ends its finite scan. Rechecking an unchanged
-- row has no effect. Nodes stay queued at most once.
def schedule (q : List String) (p : String) : List String :=
  if p ∈ q then q else q ++ [p]

def scanned (g : Graph) (r : Rows) (d : String) : Prop :=
  ∀ p c, g.edge p d → missing_capability (r d c) (r p c) = false

inductive Queue (g : Graph) : Rows → List String → Prop where
  | initial {r q} : (∀ p c, r p c = true ↔ g.direct p c) →
      (∀ p d, g.edge p d → d ∈ q) → Queue g r q
  | grow {r q p d c} : Queue g r (d :: q) → g.edge p d →
      missing_capability (r d c) (r p c) = true →
      Queue g (visit r p d) (schedule (d :: q) p)
  | retire {r q d} : Queue g r (d :: q) → scanned g r d → Queue g r q

theorem queue_invariant {g : Graph} {r : Rows} {q : List String} (run : Queue g r q) :
    Worklist g r ∧ ∀ d, d ∉ q → scanned g r d := by
  induction run with
  | initial start queued =>
    exact ⟨.seed _ start, fun d absent p _ active => False.elim (absent (queued p d active))⟩
  | @grow r q parent child cap _ active _ ih =>
    refine ⟨.edge ih.1 active, ?_⟩
    intro d absent p c edge
    have kept : d ∉ child :: q ∧ d ≠ parent := by
      unfold schedule at absent
      split at absent
      · rename_i member
        exact ⟨absent, fun h => absent (h.symm ▸ member)⟩
      · simpa [and_assoc] using absent
    have before := ih.2 d kept.1 p c edge
    cases here : r p c <;> cases there : r d c <;>
      simp [visit, missing_capability, here, there, kept.2] at before ⊢
  | @retire r q child _ done ih =>
    refine ⟨ih.1, ?_⟩
    intro d absent
    by_cases h : d = child
    · exact h.symm ▸ done
    · exact ih.2 d (by simp [h, absent])

theorem empty_queue_exact {g : Graph} {r : Rows} (run : Queue g r []) :
    Worklist g r ∧ quiescent g r := by
  have inv := queue_invariant run
  exact ⟨inv.1, fun p d c => inv.2 d (by simp) p c⟩

-- A finite package-by-capability matrix supplies the termination measure.
-- Repeated entries are harmless. One new bit pays for an enqueue and
-- retiring a child consumes a queue slot.
abbrev Cells := List (String × String)

def holes (r : Rows) (cells : Cells) : Nat :=
  (cells.filter (fun x => !(r x.1 x.2))).length

theorem visit_monotone (r : Rows) (p d : String) (cells : Cells) :
    holes (visit r p d) cells ≤ holes r cells := by
  unfold holes
  induction cells with
  | nil => exact Nat.le_refl _
  | cons x xs ih =>
    by_cases h : r x.1 x.2 = true
    · simp [visit, h] at ih ⊢
      exact ih
    · simp only [List.filter_cons]
      split <;> split <;> simp_all <;> omega

theorem growth_consumes_cell {r : Rows} {p d c : String} {cells : Cells}
    (present : (p, c) ∈ cells) (grow : missing_capability (r d c) (r p c) = true) :
    holes (visit r p d) cells < holes r cells := by
  induction cells with
  | nil => simp at present
  | cons x xs ih =>
    rcases List.mem_cons.mp present with rfl | later
    · have old := ((missing_capability_exact ..).mp grow).2
      have updated : visit r p d p c = true := by simp [visit, grow]
      have bound := visit_monotone r p d xs
      simpa [holes, updated, old] using Nat.lt_succ_of_le bound
    · specialize ih later
      by_cases h : r x.1 x.2 = true
      · simp [holes, visit, h] at ih ⊢
        exact ih
      · unfold holes at ih ⊢
        simp only [List.filter_cons]
        split <;> split <;> simp_all <;> omega

def covers (g : Graph) (cells : Cells) : Prop :=
  ∀ p d c, g.edge p d → Origin g c d → (p, c) ∈ cells

def remaining (cells : Cells) (r : Rows) (q : List String) : Nat :=
  2 * holes r cells + q.length

theorem finite_queue_finishes {g : Graph} {cells : Cells} (finite : covers g cells)
    {r : Rows} {q : List String} (run : Queue g r q) :
    ∃ s, Queue g s [] := by
  suffices ∀ n r q, Queue g r q → remaining cells r q ≤ n → ∃ s, Queue g s [] from
    this _ r q run (Nat.le_refl _)
  intro n
  induction n with
  | zero =>
    intro r q run bound
    cases q with
    | nil => exact ⟨r, run⟩
    | cons d q => simp [remaining] at bound
  | succ n ih =>
    intro r q run bound
    cases q with
    | nil => exact ⟨r, run⟩
    | cons d q =>
      by_cases done : scanned g r d
      · apply ih r q (.retire run done)
        simp only [remaining, List.length_cons] at bound ⊢
        omega
      · have missed : ∃ p c, g.edge p d ∧ missing_capability (r d c) (r p c) = true := by
          apply Classical.byContradiction
          intro missing
          apply done
          intro p c edge
          cases h : missing_capability (r d c) (r p c)
          · rfl
          · exact False.elim (missing ⟨p, c, edge, h⟩)
        obtain ⟨p, c, active, grew⟩ := missed
        have bit := ((missing_capability_exact ..).mp grew).1
        have source := (worklist_bounds (queue_invariant run).1 d c).2 bit
        have less := growth_consumes_cell (finite p d c active source) grew
        apply ih _ _ (.grow run active grew)
        unfold remaining at bound ⊢
        rw [List.length_cons] at bound
        unfold schedule
        split <;> simp only [List.length_append, List.length_cons, List.length_nil] <;> omega

-- manifest_toml.ves, struct_value at S_MANIFEST. A successful parser
-- supplies a text arena and linked entries. Offsets, entry IDs and source
-- spans can all change across edits. Compare their decoded keys and
-- subtrees, never the IDs. An invalid link or key cannot yield a manifest.
structure Entry (V : Type) where
  offset : Nat
  length : Nat
  kind : Kind
  subtree : V
  next : Option Nat

structure Document (V : Type) where
  text : ByteArray
  first : Option Nat
  entry : Nat → Option (Entry V)

def readKey (doc : Document Value) (e : Entry Value) : Option String :=
  let stop := e.offset + e.length
  if stop > doc.text.size then none
  else String.fromUTF8? (doc.text.extract e.offset stop)

inductive Entries (doc : Document Value) : Option Nat → List (Field Value) → Prop where
  | nil : Entries doc none []
  | cons {i e name tail} : doc.entry i = some e → readKey doc e = some name →
      Entries doc e.next tail → Entries doc (some i) (⟨name, e.kind, e.subtree⟩ :: tail)

-- The field_of lookup is checked against the actual name even for a hash
-- collision. Slots hold the corresponding JSON slices in the output arena.
abbrev Slots := String → Option String

def known : String → Bool
  | "package" | "features" | "dependencies" | "build-sandbox" |
    "resolver" | "verification" => true
  | _ => false

theorem schema_disjoint (name : String) (kind : Kind)
    (skip : omit_unknown_field true (tableValue kind) name = true) :
    known name = false := by
  obtain ⟨_, _, h⟩ := (omitted_fields_are_exact ..).mp skip
  rcases h with rfl | rfl | rfl | rfl <;> decide

def writeSlot (child : Field Value → Option String) (state : Option Slots)
    (f : Field Value) : Option Slots := do
  let slots ← state
  if known f.name then
    let json ← child f
    return fun key => if key == f.name then some json else slots key
  else none

def entryStep (child : Field Value → Option String) (state : Option Slots)
    (f : Field Value) : Option Slots :=
  if known f.name then writeSlot child state f
  else if omit_unknown_field true (tableValue f.kind) f.name then state
  else none

theorem entry_correspondence (child : Field Value → Option String)
    (state : Option Slots) (f : Field Value) :
    entryStep child state f = step (writeSlot child) state f := by
  cases skip : omit_unknown_field true (tableValue f.kind) f.name with
  | true => simp [entryStep, step, skip, schema_disjoint _ _ skip]
  | false =>
    cases h : known f.name
    · cases state <;> simp [entryStep, step, skip, writeSlot, h]
    · simp [entryStep, step, skip, h]

noncomputable def walk (doc : Document Value) (child : Field Value → Option String) :
    Nat → Option Nat → Option Slots → Option Slots
  | _, none, state => state
  | 0, some _, _ => none
  | n + 1, some i, state => do
    let e ← doc.entry i
    let key ← readKey doc e
    walk doc child n e.next (entryStep child state ⟨key, e.kind, e.subtree⟩)

theorem walk_correspondence {doc : Document Value} {cursor fields}
    (path : Entries doc cursor fields) (child : Field Value → Option String)
    (initial : Option Slots) (fuel : Nat) (enough : fields.length ≤ fuel) :
    walk doc child fuel cursor initial =
      (fields.filter keep).foldl (writeSlot child) initial := by
  rw [← whole_document]
  induction path generalizing initial fuel with
  | nil => cases fuel <;> rfl
  | cons lookup key _ ih =>
    cases fuel with
    | zero => simp at enough
    | succ n =>
      simp only [walk, lookup, key, Option.bind_eq_bind, Option.bind_some,
        entry_correspondence, List.foldl_cons]
      exact ih _ n (by simpa using enough)

-- Declaration order, required package, and the five defaults of put_default.
def render (slots : Slots) : Option ByteArray := do
  let pkg ← slots "package"
  return ("{\"package\":" ++ pkg ++
    ",\"features\":" ++ (slots "features").getD "{}" ++
    ",\"dependencies\":" ++ (slots "dependencies").getD "{}" ++
    ",\"build-sandbox\":" ++ (slots "build-sandbox").getD "null" ++
    ",\"resolver\":" ++ (slots "resolver").getD "null" ++
    ",\"verification\":" ++ (slots "verification").getD "null" ++ "}").toUTF8

noncomputable def manifest (parse : ByteArray → Option (Document Value)) (child : Field Value → Option String)
    (src : ByteArray) (fuel : Nat) : Option ByteArray := do
  let doc ← parse src
  let slots ← walk doc child fuel doc.first (some (fun _ => none))
  render slots

theorem manifest_bytes_equal (parse : ByteArray → Option (Document Value))
    (child : Field Value → Option String) {src dst : ByteArray} {x y : Document Value}
    (left : parse src = some x) (right : parse dst = some y) {a b : List (Field Value)}
    (xs : Entries x x.first a) (ys : Entries y y.first b) (edit : TestEdit a b)
    {n m : Nat} (nx : a.length ≤ n) (ny : b.length ≤ m) :
    manifest parse child src n = manifest parse child dst m := by
  simp only [manifest, left, right, Option.bind_eq_bind, Option.bind_some,
    walk_correspondence xs child _ n nx,
    walk_correspondence ys child _ m ny, test_edit_erases edit]

-- Compose the arena walk and JSON serialization with two independent
-- worklist runs. The resolver sees only the serialized bytes.
theorem manifest_to_capability_projection (parse : ByteArray → Option (Document Value))
    (child : Field Value → Option String) (resolve : ByteArray → Option Graph)
    {src dst : ByteArray} {x y : Document Value}
    (left : parse src = some x) (right : parse dst = some y) {a b : List (Field Value)}
    (xs : Entries x x.first a) (ys : Entries y y.first b) (edit : TestEdit a b)
    {n m : Nat} (nx : a.length ≤ n) (ny : b.length ≤ m)
    {g h : Graph} (first : (manifest parse child src n).bind resolve = some g)
    (second : (manifest parse child dst m).bind resolve = some h)
    {r s : Rows} (ran : Queue g r []) (reran : Queue h s []) :
    r = s ∧ (accepted g ↔ accepted h) := by
  rw [manifest_bytes_equal parse child left right xs ys edit nx ny, second] at first
  cases Option.some.inj first
  refine ⟨?_, Iff.rfl⟩
  obtain ⟨ran, finished⟩ := empty_queue_exact ran
  obtain ⟨reran, settled⟩ := empty_queue_exact reran
  funext p c
  exact Bool.eq_iff_iff.mpr ((committed_row_exact ran finished p c).trans
    (committed_row_exact reran settled p c).symm)

end LoomProjection

theorem extracted_test_tables_preserve_published_capabilities {Entry State Caps : Type}
    (root table : Entry → Bool) (name : Entry → String)
    (decode : State → Entry → State) (publish : State → Caps) (initial : State)
    (before overlay after : List Entry)
    (testOnly : ∀ entry ∈ overlay, root entry = true ∧ table entry = true ∧
      (name entry = "dev-dependencies" ∨ name entry = "test-sandbox" ∨
        name entry = "test-containers" ∨ name entry = "test-artifacts")) :
    let skip := fun entry => omit_unknown_field (root entry) (table entry) (name entry)
    let step := AnvilIntegrationSafety.productionStep skip decode
    publish ((before ++ overlay ++ after).foldl step initial) =
      publish ((before ++ after).foldl step initial) := by
  exact AnvilIntegrationSafety.dev_sandbox_preserves_published_capabilities
    _ decode publish initial before overlay after
    (fun entry mem => (omitted_fields_are_exact _ _ _).2 (testOnly entry mem))

end Vesper
