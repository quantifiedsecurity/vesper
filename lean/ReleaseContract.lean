import Std

namespace Vesper.ReleaseContract

-- A row describes required capabilities after resolution of active edges.
-- A successful final check includes the budget at *each* outgoing edge.
variable {Pkg Cap : Type}

structure Graph (P C : Type) where
  edge : P → P → Prop
  direct : P → C → Prop
  ceiling : P → C → Prop
  budget : P → P → C → Prop

variable (g : Graph Pkg Cap)

inductive Uses : Pkg → Cap → Prop
  | localUse {p c} : g.direct p c → Uses p c
  | through {p q c} : g.edge p q → Uses q c → Uses p c

structure Closed (row : Pkg → Cap → Prop) : Prop where
  seed : ∀ p c, g.direct p c → row p c
  propagate : ∀ p q c, g.edge p q → row q c → row p c

theorem least_closed (row : Pkg → Cap → Prop) (closed : Closed g row)
    {p c} (use : Uses g p c) : row p c := by
  induction use with
  | localUse h => exact closed.seed _ _ h
  | through edge _ ih => exact closed.propagate _ _ _ edge ih

def Checked (row : Pkg → Cap → Prop) : Prop :=
  Closed g row ∧ (∀ p c, row p c → g.ceiling p c) ∧
    (∀ p q c, g.edge p q → row q c → g.budget p q c)

-- Cycles need no special case. A denied reachable use refutes the existence
-- of *any* successful closed assignment, including overapproximations.
theorem ceiling_exact :
    (∃ row, Checked g row) ↔
      (∀ p c, Uses g p c → g.ceiling p c) ∧
      (∀ p q c, g.edge p q → Uses g q c → g.budget p q c) := by
  constructor
  · rintro ⟨row, closed, node, edge⟩
    exact ⟨fun p c h => node p c (least_closed g row closed h),
      fun p q c e h => edge p q c e (least_closed g row closed h)⟩
  · intro checks
    exact ⟨Uses g, ⟨fun _ _ => Uses.localUse, fun _ _ _ => Uses.through⟩, checks⟩

-- Equal canonical identities are required for one matched export.
structure Identity where
  signature : String
  fields : String
  model : String
  size : Nat
  alignment : Nat
  offsets : List Nat
  exact : Bool
  deriving DecidableEq

structure Export where
  key : Identity
  bound : Nat

def Compatible (a b : Export) : Prop :=
  a.key = b.key ∧ b.bound ≤ a.bound ∧ (a.key.exact = true → b.bound = a.bound)

theorem upgrade_chain {a b c : Export} (ab : Compatible a b) (bc : Compatible b c) :
    Compatible a c := by
  refine ⟨ab.1.trans bc.1, Nat.le_trans bc.2.1 ab.2.1, ?_⟩
  intro exactGrade
  exact (bc.2.2 (ab.1 ▸ exactGrade)).trans (ab.2.2 exactGrade)

-- Client proofs may depend on all identity components and on the observed
-- cost. Exact clients require equality even when a cheaper implementation
-- would satisfy the corresponding upper bound.
def Permitted (e : Export) (cost : Nat) : Prop :=
  cost ≤ e.bound ∧ (e.key.exact = true → cost = e.bound)

theorem client_transport {a b : Export} (ok : Compatible a b)
    (client : Identity → Nat → Prop)
    (proof : ∀ cost, Permitted a cost → client a.key cost)
    (cost : Nat) (h : Permitted b cost) : client b.key cost := by
  rw [← ok.1]
  apply proof
  refine ⟨Nat.le_trans h.1 ok.2.1, ?_⟩
  intro exactGrade
  exact (h.2 (ok.1 ▸ exactGrade)).trans (ok.2.2 exactGrade)

theorem distinct_brand_rejected {a b : Export}
    (different : a.key.model ≠ b.key.model) : ¬ Compatible a b :=
  fun ok => different (congrArg Identity.model ok.1)

-- One key per exported symbol or named layout. A table entry is its
-- complete declaration, including the order of parameter and field lists.
-- Keys in the two namespaces must be distinguished by the producer.
-- Intern keys across both builds. The payload retains the original
-- qualified key alongside the declaration, so sharing a numeric key
-- cannot make a differently named declaration compare equal.
abbrev Table := List (Nat × String)

def checkTable (old new : Table) : Bool :=
  decide (old.map Prod.fst).Nodup && decide (new.map Prod.fst).Nodup &&
    old.all fun row => new.lookup row.1 == some row.2

theorem table_exact (old new : Table) :
    checkTable old new = true ↔
      (old.map Prod.fst).Nodup ∧ (new.map Prod.fst).Nodup ∧
      ∀ entry ∈ old, new.lookup entry.1 = some entry.2 := by
  simp [checkTable, List.all_eq_true, and_assoc]

private theorem lookup_entry {rows : Table} (unique : (rows.map Prod.fst).Nodup)
    {entry : Nat × String} (hit : entry ∈ rows) :
    rows.lookup entry.1 = some entry.2 := by
  induction rows with
  | nil => contradiction
  | cons head tail ih =>
    obtain ⟨k, value⟩ := head
    simp only [List.map_cons, List.nodup_cons] at unique
    rcases List.mem_cons.mp hit with eq | mem
    · simp [eq, List.lookup]
    · have ne : entry.1 ≠ k := fun eq =>
        unique.1 (List.mem_map.mpr ⟨entry, mem, eq⟩)
      simp [List.lookup, beq_eq_false_iff_ne.mpr ne, ih unique.2 mem]

-- Sort by interned key to make comparison linear in the table length:
-- the concrete proof can use reflexivity on complete declarations
-- instead of computing string equality inside the kernel.
theorem ordered_extension (old new : Table)
    (oldKeys : old.map Prod.fst = List.range old.length)
    (newKeys : new.map Prod.fst = List.range new.length)
    (preserved : new.take old.length = old) :
    checkTable old new = true := by
  have unique : (new.map Prod.fst).Nodup := newKeys.symm ▸ List.nodup_range
  refine (table_exact old new).mpr ⟨by rw [oldKeys]; exact List.nodup_range, unique, ?_⟩
  intro entry mem
  exact lookup_entry unique (List.mem_of_mem_take (preserved.symm ▸ mem : entry ∈ new.take old.length))

-- Clients can use many symbols and repeat a lookup arbitrarily. They
-- only require definitions present in the baseline, so adding an export
-- is harmless. This does not identify a declaration with machine code.
theorem table_transport {old new : Table} (ok : checkTable old new = true)
    (required : List Nat) (known : ∀ key ∈ required, (old.lookup key).isSome)
    (client : List (Option String) → Prop) (valid : client (required.map (old.lookup ·))) :
    client (required.map (new.lookup ·)) := by
  have agree : required.map (new.lookup ·) = required.map (old.lookup ·) := by
    apply List.map_congr_left
    intro key mem
    obtain ⟨payload, hit⟩ := Option.isSome_iff_exists.mp (known key mem)
    rw [hit]
    obtain ⟨before, after, eq, _⟩ := List.lookup_eq_some_iff.mp hit
    exact (table_exact _ _ |>.mp ok).2.2 (key, payload) (by simp [eq])
  rwa [agree]

-- The export checker decodes a target's word counts into bytes. Each row
-- is one variant. A tag, if present, precedes the first payload field.
-- Shorter variants may leave unused storage after the last field.
structure VariantLayout where
  name : String
  size : Nat
  payloadStart : Nat
  fields : List (Nat × Nat)

def packed (size cursor : Nat) : List (Nat × Nat) → Bool
  | [] => decide (cursor ≤ size)
  | (offset, width) :: rest =>
    decide (offset = cursor ∧ 0 < width) && packed size (cursor + width) rest

def LayoutBounds (layout : VariantLayout) : Prop :=
  ∀ before offset width after,
    layout.fields = before ++ (offset, width) :: after →
    offset = layout.payloadStart + (before.map Prod.snd).sum ∧
      0 < width ∧ offset + width ≤ layout.size

private theorem packed_end {size cursor : Nat} {fields : List (Nat × Nat)}
    (ok : packed size cursor fields = true) : cursor ≤ size := by
  induction fields generalizing cursor with
  | nil => simpa [packed] using ok
  | cons field rest ih =>
    simp only [packed, Bool.and_eq_true] at ok
    exact Nat.le_trans (Nat.le_add_right _ field.2) (ih ok.2)

-- This covers every field, including repeated types and empty prefixes.
-- Its offset is exactly the end of the preceding fields. Thus payloads
-- neither overlap the tag nor overlap one another within a variant.
theorem layout_bounds (layouts : List VariantLayout)
    (ok : (layouts.all fun v => packed v.size v.payloadStart v.fields) = true) :
    ∀ v ∈ layouts, LayoutBounds v := by
  intro v member before offset width after split
  have valid := List.all_eq_true.mp ok v member
  rw [split] at valid
  clear split
  generalize v.payloadStart = start at *
  induction before generalizing start with
  | nil =>
    simp only [List.nil_append, packed, Bool.and_eq_true, decide_eq_true_eq] at valid
    obtain ⟨⟨rfl, positive⟩, tail⟩ := valid
    exact ⟨by simp, positive, packed_end tail⟩
  | cons head rest ih =>
    simp only [List.cons_append, packed, Bool.and_eq_true] at valid
    obtain ⟨position, bounds⟩ := ih _ valid.2
    exact ⟨by simpa [Nat.add_assoc] using position, bounds⟩

-- The ABI consumer addresses bytes relative to an aligned object base.
-- The release task supplies the word width and address space for the target.
def aligned (word limit : Nat) (v : VariantLayout) : Bool :=
  decide (0 < word ∧ v.size < limit ∧ v.size % word = 0 ∧ v.payloadStart % word = 0) &&
    v.fields.all (fun f => decide (f.1 % word = 0 ∧ f.2 % word = 0))

def FieldAccess (word limit : Nat) (v : VariantLayout) : Prop :=
  ∀ base, base % word = 0 → base + v.size ≤ limit →
    ∀ before offset width after,
      v.fields = before ++ (offset, width) :: after →
      (base + offset) % word = 0 ∧ width % word = 0 ∧
      ∀ byte, byte < width →
        base + v.payloadStart ≤ base + offset + byte ∧
        base + offset + byte < base + v.size ∧
        base + offset + byte < limit ∧
        ∀ middle next count tail, after = middle ++ (next, count) :: tail →
          base + offset + byte < base + next

theorem field_access (word limit : Nat) (layouts : List VariantLayout)
    (bounds : ∀ v ∈ layouts, LayoutBounds v)
    (ok : layouts.all (aligned word limit) = true) :
    ∀ v ∈ layouts, FieldAccess word limit v := by
  intro v mem base ha fits before offset width after split
  have valid := List.all_eq_true.mp ok v mem
  have here : (offset, width) ∈ v.fields := by simp [split]
  obtain ⟨pos, _, endBound⟩ := bounds v mem _ _ _ _ split
  simp only [aligned, Bool.and_eq_true] at valid
  have spans := List.all_eq_true.mp valid.2 (offset, width) here
  have parts : offset % word = 0 ∧ width % word = 0 := of_decide_eq_true spans
  refine ⟨by rw [Nat.add_mod, ha, parts.1]; simp, parts.2, ?_⟩
  intro byte within
  refine ⟨by omega, by omega, by omega, ?_⟩
  intro middle next count tail later
  have joined : v.fields = (before ++ (offset, width) :: middle) ++ (next, count) :: tail := by
    simp [split, later]
  have following := (bounds v mem _ _ _ _ joined).1
  simp only [List.map_append, List.map_cons, List.sum_append, List.sum_cons] at following
  omega

-- Authenticated export compatibility binds a matched export to its target
-- triple, word width, payload start, field widths, and canonical layout and
-- model digests. Forged or unattested identities fail closed.
structure AuthenticatedExport where
  exp : Export
  target : String
  wordBytes : Nat
  payloadStart : Nat
  widths : List Nat
  layoutDigest : String
  modelDigest : String

def AuthenticatedExport.variant (e : AuthenticatedExport) : VariantLayout :=
  ⟨e.exp.key.signature, e.exp.key.size, e.payloadStart, e.exp.key.offsets.zip e.widths⟩

def Attested (limit : Nat) (e : AuthenticatedExport) : Prop :=
  e.target ≠ "" ∧ e.modelDigest ≠ "" ∧ e.layoutDigest ≠ "" ∧
  e.exp.key.model = e.modelDigest ∧
  0 < e.wordBytes ∧ e.exp.key.alignment ≠ 0 ∧ e.exp.key.alignment % e.wordBytes = 0 ∧
  e.exp.key.offsets.length = e.widths.length ∧
  packed e.exp.key.size e.payloadStart (e.exp.key.offsets.zip e.widths) = true ∧
  aligned e.wordBytes limit e.variant = true

def AuthenticatedCompatible (limit : Nat) (a b : AuthenticatedExport) : Prop :=
  Attested limit a ∧ Attested limit b ∧
  a.target = b.target ∧ a.wordBytes = b.wordBytes ∧
  a.payloadStart = b.payloadStart ∧ a.widths = b.widths ∧
  a.layoutDigest = b.layoutDigest ∧ a.modelDigest = b.modelDigest ∧
  Compatible a.exp b.exp

theorem authenticated_compatible_sound {limit : Nat} {a b : AuthenticatedExport}
    (ok : AuthenticatedCompatible limit a b) :
    Compatible a.exp b.exp ∧
    LayoutBounds a.variant ∧ LayoutBounds b.variant ∧
    FieldAccess a.wordBytes limit a.variant ∧ FieldAccess b.wordBytes limit b.variant := by
  have haBounds : LayoutBounds a.variant :=
    layout_bounds [a.variant]
      (by simpa [AuthenticatedExport.variant] using ok.1.2.2.2.2.2.2.2.2.1)
      a.variant (by simp)
  have hbBounds : LayoutBounds b.variant :=
    layout_bounds [b.variant]
      (by simpa [AuthenticatedExport.variant] using ok.2.1.2.2.2.2.2.2.2.2.1)
      b.variant (by simp)
  have haAccess : FieldAccess a.wordBytes limit a.variant :=
    field_access a.wordBytes limit [a.variant]
      (fun v hv => by simp at hv; simpa [hv] using haBounds)
      (by simpa using ok.1.2.2.2.2.2.2.2.2.2)
      a.variant (by simp)
  have hbAccess : FieldAccess b.wordBytes limit b.variant :=
    field_access b.wordBytes limit [b.variant]
      (fun v hv => by simp at hv; simpa [hv] using hbBounds)
      (by simpa using ok.2.1.2.2.2.2.2.2.2.2.2)
      b.variant (by simp)
  exact ⟨ok.2.2.2.2.2.2.2.2, haBounds, hbBounds, haAccess, hbAccess⟩

theorem forged_target_rejected {limit : Nat} {a b : AuthenticatedExport}
    (bad : a.target ≠ b.target ∨ a.target = "") : ¬ AuthenticatedCompatible limit a b := by
  intro ok
  rcases bad with ne | empty
  · exact ne ok.2.2.1
  · exact ok.1.1 empty

theorem forged_model_rejected {limit : Nat} {a b : AuthenticatedExport}
    (bad : a.modelDigest ≠ b.modelDigest ∨ a.modelDigest = "" ∨ a.exp.key.model ≠ a.modelDigest) :
    ¬ AuthenticatedCompatible limit a b := by
  intro ok
  rcases bad with ne | empty | unlinked
  · exact ne ok.2.2.2.2.2.2.2.1
  · exact ok.1.2.1 empty
  · exact unlinked ok.1.2.2.2.1

theorem forged_digest_rejected {limit : Nat} {a b : AuthenticatedExport}
    (bad : a.layoutDigest ≠ b.layoutDigest ∨ a.layoutDigest = "") :
    ¬ AuthenticatedCompatible limit a b := by
  intro ok
  rcases bad with ne | empty
  · exact ne ok.2.2.2.2.2.2.1
  · exact ok.1.2.2.1 empty

theorem authenticated_upgrade_chain {limit : Nat} {a b c : AuthenticatedExport}
    (ab : AuthenticatedCompatible limit a b) (bc : AuthenticatedCompatible limit b c) :
    AuthenticatedCompatible limit a c :=
  ⟨ab.1, bc.2.1,
    ab.2.2.1.trans bc.2.2.1,
    ab.2.2.2.1.trans bc.2.2.2.1,
    ab.2.2.2.2.1.trans bc.2.2.2.2.1,
    ab.2.2.2.2.2.1.trans bc.2.2.2.2.2.1,
    ab.2.2.2.2.2.2.1.trans bc.2.2.2.2.2.2.1,
    ab.2.2.2.2.2.2.2.1.trans bc.2.2.2.2.2.2.2.1,
    upgrade_chain ab.2.2.2.2.2.2.2.2 bc.2.2.2.2.2.2.2.2⟩

theorem authenticated_client_transport {limit : Nat} {a b : AuthenticatedExport}
    (ok : AuthenticatedCompatible limit a b)
    (client : Identity → String → Nat → Prop)
    (proof : ∀ cost, Permitted a.exp cost → client a.exp.key a.target cost)
    (cost : Nat) (h : Permitted b.exp cost) :
    client b.exp.key b.target cost ∧ FieldAccess b.wordBytes limit b.variant := by
  have sound := authenticated_compatible_sound ok
  refine ⟨?_, sound.2.2.2.2⟩
  rw [← ok.2.2.1]
  exact client_transport sound.1 (fun id c => client id a.target c) proof cost h

-- Release coverage and emitted-ABI correspondence.
def SymbolsCovered (expected emitted : List Nat) : Prop :=
  expected ≠ [] ∧ expected.Nodup ∧ expected = emitted

inductive PassingMode where
  | byValue (words : Nat)
  | byPointer (size alignment : Nat)
  deriving DecidableEq

def passingMode (e : AuthenticatedExport) : PassingMode :=
  if e.exp.key.size ≤ e.wordBytes then
    PassingMode.byValue e.exp.key.size
  else
    PassingMode.byPointer e.exp.key.size e.exp.key.alignment

theorem passing_mode_preserved {limit : Nat} {a b : AuthenticatedExport}
    (ok : AuthenticatedCompatible limit a b) :
    passingMode a = passingMode b := by
  have hkey := ok.2.2.2.2.2.2.2.2.1
  have hword := ok.2.2.2.1
  simp [passingMode, hkey, hword]

structure EmittedABI where
  target : String
  wordBytes : Nat
  limit : Nat
  table : Table
  expectedSymbols : List Nat
  emittedSymbols : List Nat
  exports : List AuthenticatedExport
  layouts : List VariantLayout

def AbiCorresponds (abi : EmittedABI) : Prop :=
  abi.target ≠ "" ∧ 0 < abi.wordBytes ∧
  SymbolsCovered abi.expectedSymbols abi.emittedSymbols ∧
  (∀ e ∈ abi.exports, Attested abi.limit e ∧ e.target = abi.target ∧ e.wordBytes = abi.wordBytes) ∧
  (abi.layouts.all fun v => packed v.size v.payloadStart v.fields) = true ∧
  (abi.layouts.all (aligned abi.wordBytes abi.limit)) = true

theorem ordered_table_hashes (oldKeys newKeys : List Nat) (oldRows newRows : List String)
    (hOldLen : oldKeys.length = oldRows.length)
    (hNewLen : newKeys.length = newRows.length)
    (hLe : oldKeys.length ≤ newKeys.length)
    (hOldKeys : oldKeys = List.range oldKeys.length)
    (hNewKeys : newKeys = List.range newKeys.length)
    (hMatch : ∀ i (hi : i < oldRows.length), oldRows[i] = newRows[i]'(by omega)) :
    checkTable (oldKeys.zip oldRows) (newKeys.zip newRows) = true := by
  have hOldZipLen : (oldKeys.zip oldRows).length = oldKeys.length := by
    simp [List.length_zip, hOldLen]
  have hNewZipLen : (newKeys.zip newRows).length = newKeys.length := by
    simp [List.length_zip, hNewLen]
  have hOldFst : (oldKeys.zip oldRows).map Prod.fst = List.range (oldKeys.zip oldRows).length := by
    rw [hOldZipLen, List.map_fst_zip (by omega), hOldKeys]
    simp
  have hNewFst : (newKeys.zip newRows).map Prod.fst = List.range (newKeys.zip newRows).length := by
    rw [hNewZipLen, List.map_fst_zip (by omega), hNewKeys]
    simp
  have hTake : (newKeys.zip newRows).take (oldKeys.zip oldRows).length = oldKeys.zip oldRows := by
    apply List.ext_getElem
    · simp [hOldZipLen, hNewZipLen, hLe]
    · intro i h1 h2
      have hi : i < oldKeys.length := by simpa [hOldZipLen] using h2
      have hiOld : i < oldRows.length := by omega
      have hiNew : i < newKeys.length := by omega
      have hiNewR : i < newRows.length := by omega
      have hOldKeyI : oldKeys[i]'hi = i := by
        have := congrArg (fun l => l[i]?) hOldKeys
        simpa [hi] using this
      have hNewKeyI : newKeys[i]'hiNew = i := by
        have := congrArg (fun l => l[i]?) hNewKeys
        simpa [hiNew] using this
      simp [List.getElem_take, List.getElem_zip, hOldKeyI, hNewKeyI, hMatch i hiOld]
  exact ordered_extension (oldKeys.zip oldRows) (newKeys.zip newRows) hOldFst hNewFst hTake

theorem strictly_increasing_nodup (xs : List Nat)
    (hInc : ∀ i j (hi : i < xs.length) (hj : j < xs.length), i < j → xs[i] < xs[j]) :
    xs.Nodup := by
  induction xs with
  | nil => simp
  | cons x rest ih =>
    rw [List.nodup_cons]
    constructor
    · intro hmem
      obtain ⟨j, hj, hxj⟩ := List.getElem_of_mem hmem
      have hlt := hInc 0 (j + 1) (by simp) (by simp; omega) (by omega)
      simp at hlt
      omega
    · apply ih
      intro i j hi hj hij
      have hlt := hInc (i + 1) (j + 1) (by simp; omega) (by simp; omega) (by omega)
      simpa using hlt

theorem emitted_abi_upgrade {old new : EmittedABI}
    (hOld : AbiCorresponds old) (hNew : AbiCorresponds new)
    (hTarget : old.target = new.target) (hWord : old.wordBytes = new.wordBytes)
    (hLimit : old.limit = new.limit)
    (hTable : checkTable old.table new.table = true)
    (hExports : ∀ a ∈ old.exports, ∃ b ∈ new.exports, AuthenticatedCompatible old.limit a b) :
    (∀ (required : List Nat), (∀ key ∈ required, (old.table.lookup key).isSome) →
       ∀ (client : List (Option String) → Prop),
       client (required.map (old.table.lookup ·)) → client (required.map (new.table.lookup ·))) ∧
    (∀ a ∈ old.exports, ∃ b ∈ new.exports,
       passingMode a = passingMode b ∧
       ∀ (client : Identity → String → Nat → Prop),
         (∀ cost, Permitted a.exp cost → client a.exp.key a.target cost) →
         ∀ (cost : Nat), Permitted b.exp cost →
         client b.exp.key b.target cost ∧ FieldAccess b.wordBytes new.limit b.variant) ∧
    (∀ v ∈ new.layouts, LayoutBounds v ∧ FieldAccess new.wordBytes new.limit v) := by
  have _ := hOld.1
  have _ := hTarget
  have _ := hWord
  refine ⟨fun required known client valid => table_transport hTable required known client valid, ?_, ?_⟩
  · intro a ha
    obtain ⟨b, hb, hCompat⟩ := hExports a ha
    refine ⟨b, hb, passing_mode_preserved hCompat, ?_⟩
    intro client proof cost hPerm
    rw [← hLimit]
    exact authenticated_client_transport hCompat client proof cost hPerm
  · have hBounds : ∀ v ∈ new.layouts, LayoutBounds v := layout_bounds new.layouts hNew.2.2.2.2.1
    have hAccess : ∀ v ∈ new.layouts, FieldAccess new.wordBytes new.limit v :=
      field_access new.wordBytes new.limit new.layouts hBounds hNew.2.2.2.2.2
    intro v hv
    exact ⟨hBounds v hv, hAccess v hv⟩

/-- Exact passing-mode characterization: an export is passed by value iff its
identity size fits in one word, and by pointer otherwise; compatible upgrades
preserve this classification. -/
theorem passing_mode_by_value_or_pointer {limit : Nat} {a b : AuthenticatedExport}
    (ok : AuthenticatedCompatible limit a b) :
    (passingMode a = PassingMode.byValue a.exp.key.size ∧
      passingMode b = PassingMode.byValue b.exp.key.size ∧
      a.exp.key.size ≤ a.wordBytes) ∨
    (passingMode a = PassingMode.byPointer a.exp.key.size a.exp.key.alignment ∧
      passingMode b = PassingMode.byPointer b.exp.key.size b.exp.key.alignment ∧
      a.wordBytes < a.exp.key.size) := by
  have hpres := passing_mode_preserved ok
  by_cases hle : a.exp.key.size ≤ a.wordBytes
  · left
    have ha : passingMode a = PassingMode.byValue a.exp.key.size := by
      simp [passingMode, hle]
    have hkey := ok.2.2.2.2.2.2.2.2.1
    have hb : passingMode b = PassingMode.byValue b.exp.key.size := by
      rw [← hpres, ha, hkey]
    exact ⟨ha, hb, hle⟩
  · right
    have ha : passingMode a = PassingMode.byPointer a.exp.key.size a.exp.key.alignment := by
      simp [passingMode, hle]
    have hkey := ok.2.2.2.2.2.2.2.2.1
    have hb : passingMode b = PassingMode.byPointer b.exp.key.size b.exp.key.alignment := by
      rw [← hpres, ha, hkey]
    exact ⟨ha, hb, Nat.lt_of_not_ge hle⟩

/-- Two consecutive compatible ABI upgrades preserve required table lookups
end-to-end across the three-release chain. -/
theorem emitted_abi_chain_tables {a b c : EmittedABI}
    (hab : checkTable a.table b.table = true)
    (hbc : checkTable b.table c.table = true)
    (required : List Nat)
    (known : ∀ key ∈ required, (a.table.lookup key).isSome)
    (client : List (Option String) → Prop)
    (valid : client (required.map (a.table.lookup ·))) :
    client (required.map (c.table.lookup ·)) := by
  have hmid : client (required.map (b.table.lookup ·)) :=
    table_transport hab required known client valid
  have ⟨_, _, hpres⟩ := (table_exact a.table b.table).mp hab
  have hknownB : ∀ key ∈ required, (b.table.lookup key).isSome := by
    intro key hmem
    have hlookSome := known key hmem
    have ⟨val, hlook⟩ := Option.isSome_iff_exists.mp hlookSome
    have hmemA : (key, val) ∈ a.table := by
      have aux : ∀ (t : Table), t.lookup key = some val → (key, val) ∈ t := by
        intro t ht
        induction t with
        | nil => simp [List.lookup] at ht
        | cons pair rest ih =>
          simp only [List.lookup] at ht
          cases heq : key == pair.1
          · rw [heq] at ht
            exact List.mem_cons_of_mem _ (ih ht)
          · rw [heq] at ht
            cases ht
            have hk : pair.1 = key := (eq_of_beq heq).symm
            cases hk
            exact List.mem_cons_self
      exact aux a.table hlook
    rw [hpres (key, val) hmemA]
    rfl
  exact table_transport hbc required hknownB client hmid

end Vesper.ReleaseContract
