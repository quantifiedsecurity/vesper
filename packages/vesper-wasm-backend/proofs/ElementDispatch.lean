namespace Vesper.ElementCorrespondence
open ArenaCorrespondence TableEquations

abbrev Names := Array NameSlot
def missing : UInt64 := UInt64.ofNat (UInt64.size - 1)

inductive SlotPoint where
  | entry (rows : Names) (name : UInt32)
  | start (name : UInt32) (rows : Names)
  | test (i n : UInt64) (name : UInt32) (rows : Names)
  | read (i n : UInt64) (name : UInt32) (rows : Names)
  | empty (rows : Names)
  | join (i n : UInt64) (name : UInt32) (rows : Names)
  | check (i n j : UInt64) (row : NameSlot) (name : UInt32) (rows : Names)
  | skip (i n : UInt64) (name : UInt32) (rows : Names)
  | hit (j : UInt64) (rows : Names)
  | next (i n : UInt64) (name : UInt32) (rows : Names)
  | miss (i n : UInt64) (name : UInt32) (rows : Names)
  | inc (i n : UInt64) (name : UInt32) (rows : Names)

def slotBlock (s : SlotPoint) (k : SlotPoint → UInt64) : UInt64 :=
  match s with
  | .entry r x => open_slot_of (fun y t => k (.start y t)) r x
  | .start x r => «open_$block_slot_of_0» (fun a b y t => k (.test a b y t)) x r
  | .test i n x r => «open_$block_slot_of_1» (fun a b y t => k (.read a b y t)) (k (.empty r)) i n x r
  | .read i n x r => «open_$block_slot_of_2» (fun a b c d y t => k (.check a b c d y t))
      (fun a b y t => k (.skip a b y t)) i n x r
  | .empty _ => «open_$block_slot_of_3»
  | .join i n x r => «open_$block_slot_of_4» (fun a b y t => k (.inc a b y t)) i n x r
  | .check i n j row x r => «open_$block_slot_of_5» (fun a => k (.hit a r))
      (fun a b y t => k (.next a b y t)) i n j row x r
  | .skip i n x r => «open_$block_slot_of_6» (fun a b y t => k (.join a b y t)) i n x r
  | .hit j _ => «open_$block_slot_of_7» j
  | .next i n x r => «open_$block_slot_of_8» (fun a b y t => k (.miss a b y t)) i n x r
  | .miss i n x r => «open_$block_slot_of_9» (fun a b y t => k (.join a b y t)) i n x r
  | .inc i n x r => «open_$block_slot_of_11» (fun a b y t => k (.test a b y t)) i n x r

noncomputable def slotFuel (f : Nat) (s : SlotPoint) : Option UInt64 :=
  match s with
  | .entry r x => «slot_of$fuel» f r x
  | .start x r => «$block_slot_of_0$fuel» f x r
  | .test i n x r => «$block_slot_of_1$fuel» f i n x r
  | .read i n x r => «$block_slot_of_2$fuel» f i n x r
  | .empty r => «$block_slot_of_3$fuel» f r
  | .join i n x r => «$block_slot_of_4$fuel» f i n x r
  | .check i n j row x r => «$block_slot_of_5$fuel» f i n j row x r
  | .skip i n x r => «$block_slot_of_6$fuel» f i n x r
  | .hit j r => «$block_slot_of_7$fuel» f j r
  | .next i n x r => «$block_slot_of_8$fuel» f i n x r
  | .miss i n x r => «$block_slot_of_9$fuel» f i n x r
  | .inc i n x r => «$block_slot_of_11$fuel» f i n x r

theorem slot_step_fuel : FuelStep slotBlock slotFuel := by
  intro f s
  cases s with
  | entry r x => exact .inr ⟨.start x r, fun _ => rfl, rfl⟩
  | start x r => exact .inr ⟨.test 0 r.size.toUInt64 x r, fun _ => rfl, rfl⟩
  | test i n x r =>
    by_cases h : i < n
    · refine Or.inr ⟨.read i n x r, ?_, ?_⟩
      · simp [slotBlock, «open_$block_slot_of_1», h, Id.run, pure]
      · simp [slotFuel, «$block_slot_of_1$fuel», h]
    · refine Or.inr ⟨.empty r, ?_, ?_⟩
      · simp [slotBlock, «open_$block_slot_of_1», h, Id.run, pure]
      · simp [slotFuel, «$block_slot_of_1$fuel», h]
  | read i n x r =>
    cases h : r[i.toNat]? with
    | none =>
      refine Or.inr ⟨.skip i n x r, ?_, ?_⟩
      · simp [slotBlock, «open_$block_slot_of_2», h, Id.run, pure]
      · simp [slotFuel, «$block_slot_of_2$fuel», h]
    | some row =>
      refine Or.inr ⟨.check i n i row x r, ?_, ?_⟩
      · simp [slotBlock, «open_$block_slot_of_2», h, Id.run, pure]
      · simp [slotFuel, «$block_slot_of_2$fuel», h]
  | empty r => exact .inl ⟨missing, fun _ => rfl, rfl⟩
  | join i n x r => exact .inr ⟨.inc i n x r, fun _ => rfl, rfl⟩
  | check i n j row x r =>
    by_cases h : row.name = x
    · refine Or.inr ⟨.hit j r, ?_, ?_⟩
      · simp [slotBlock, «open_$block_slot_of_5», h, Id.run, pure]
      · simp [slotFuel, «$block_slot_of_5$fuel», h]
    · refine Or.inr ⟨.next i n x r, ?_, ?_⟩
      · simp [slotBlock, «open_$block_slot_of_5», h, Id.run, pure]
      · simp [slotFuel, «$block_slot_of_5$fuel», h]
  | skip i n x r => exact .inr ⟨.join i n x r, fun _ => rfl, rfl⟩
  | hit j r => exact .inl ⟨j, fun _ => rfl, rfl⟩
  | next i n x r => exact .inr ⟨.miss i n x r, fun _ => rfl, rfl⟩
  | miss i n x r => exact .inr ⟨.join i n x r, fun _ => rfl, rfl⟩
  | inc i n x r => exact .inr ⟨.test (i+1) n x r, fun _ => rfl, rfl⟩

theorem slot_run_iff (f : Nat) (s : SlotPoint) (v : UInt64) :
    slotFuel f s = some v ↔ ∃ cost, cost ≤ f ∧ BlockRun slotBlock s cost v := by
  refine block_run_iff (fun x => ⟨x+1, by simp⟩) ?_ slot_step_fuel f s v
  intro s
  cases s <;> rfl

def first (rows : Names) (x : UInt32) : Nat := rows.findIdx (fun row => row.name == x)
def resolved (rows : Names) (x : UInt32) : UInt64 :=
  if first rows x < rows.size then (first rows x).toUInt64 else missing

-- Every nonmatching record takes seven blocks before the next test.
-- A hit takes four blocks and reaching the end takes two.
def searchCost (rows : Names) (x : UInt32) (remaining : Nat) :=
  7 * remaining + if first rows x < rows.size then 4 else 2

theorem slot_loop (r : Names) (x : UInt32) (fits : r.size < UInt64.size)
    (i : UInt64) (remaining : Nat) (pos : i.toNat + remaining = first r x) :
    BlockRun slotBlock (.test i r.size.toUInt64 x r) (searchCost r x remaining) (resolved r x) := by
  have bound : first r x ≤ r.size := Array.findIdx_le_size
  have limit : r.size.toUInt64.toNat = r.size := by simp [Nat.mod_eq_of_lt fits]
  induction remaining generalizing i with
  | zero =>
    have stop : i.toNat = first r x := by simpa using pos
    by_cases hit : first r x < r.size
    · have valid : i < r.size.toUInt64 := by rw [UInt64.lt_iff_toNat_lt, limit, stop]; exact hit
      have inRange : i.toNat < r.size := by omega
      have same : r[i.toNat].name = x := by
        have ok : (r[first r x].name == x) = true :=
          Array.findIdx_getElem (xs := r) (p := fun row : NameSlot => row.name == x) (w := hit)
        simpa [← stop] using ok
      have addr : resolved r x = i := by simp [resolved, inRange, ← stop]
      rw [addr, searchCost, ite_eq_left hit]
      refine BlockRun.jump (t := .read i r.size.toUInt64 x r) ?_
        (.jump (t := .check i r.size.toUInt64 i r[i.toNat] x r) ?_
          (.jump (t := .hit i r) ?_ (.done (fun _ => rfl))))
      · simp [slotBlock, «open_$block_slot_of_1», valid, Id.run, pure]
      · simp [slotBlock, «open_$block_slot_of_2», Array.getElem?_eq_getElem inRange, Id.run, pure]
      · simp [slotBlock, «open_$block_slot_of_5», same, Id.run, pure]
    · have done : ¬i < r.size.toUInt64 := by rw [UInt64.lt_iff_toNat_lt, limit, stop]; exact hit
      rw [resolved, searchCost, ite_eq_right hit, ite_eq_right hit]
      refine BlockRun.jump (t := .empty r) ?_ (.done (fun _ => rfl))
      simp [slotBlock, «open_$block_slot_of_1», done, Id.run, pure]
  | succ k ih =>
    have earlier : i.toNat < first r x := by omega
    have inRange : i.toNat < r.size := by omega
    have valid : i < r.size.toUInt64 := by rw [UInt64.lt_iff_toNat_lt, limit]; exact inRange
    have miss : (r[i.toNat].name == x) = false := Array.not_of_lt_findIdx earlier
    have step : (i+1).toNat = i.toNat + 1 := by
      rw [UInt64.toNat_add, Nat.mod_eq_of_lt]
      · rfl
      · change i.toNat + 1 < UInt64.size
        omega
    have tail := ih (i+1) (by rw [step]; omega)
    rw [show searchCost r x (k+1) = searchCost r x k + 7 by unfold searchCost; omega]
    refine BlockRun.jump (t := .read i r.size.toUInt64 x r) ?_
      (.jump (t := .check i r.size.toUInt64 i r[i.toNat] x r) ?_
        (.jump (t := .next i r.size.toUInt64 x r) ?_
          (.jump (t := .miss i r.size.toUInt64 x r) (fun _ => rfl)
            (.jump (t := .join i r.size.toUInt64 x r) (fun _ => rfl)
              (.jump (t := .inc i r.size.toUInt64 x r) (fun _ => rfl)
                (.jump (t := .test (i+1) r.size.toUInt64 x r) (fun _ => rfl) tail))))))
    · simp [slotBlock, «open_$block_slot_of_1», valid, Id.run, pure]
    · simp [slotBlock, «open_$block_slot_of_2», Array.getElem?_eq_getElem inRange, Id.run, pure]
    · simp [slotBlock, «open_$block_slot_of_5», miss, Id.run, pure]

def slotCost (rows : Names) (name : UInt32) := searchCost rows name (first rows name) + 2

theorem slot_executable (r : Names) (x : UInt32) (fits : r.size < UInt64.size) :
    BlockRun slotBlock (.entry r x) (slotCost r x) (resolved r x) :=
  .jump (t := .start x r) (fun _ => rfl)
    (.jump (t := .test 0 r.size.toUInt64 x r) (fun _ => rfl)
      (slot_loop r x fits 0 (first r x) (by simp)))

theorem slot_correct (r : Names) (x : UInt32) (fits : r.size < UInt64.size) (n : Nat) (v : UInt64) :
    «slot_of$fuel» n r x = some v ↔ slotCost r x ≤ n ∧ v = resolved r x := by
  change slotFuel n (.entry r x) = some v ↔ _
  rw [slot_run_iff]
  have ok := slot_executable r x fits
  constructor
  · rintro ⟨c, le, run⟩
    obtain ⟨rfl, eq⟩ := block_run_unique (fun x => ⟨x+1, by simp⟩) run ok
    exact ⟨le, eq⟩
  · rintro ⟨le, rfl⟩
    exact ⟨_, le, ok⟩

def getSeq : UInt64 := 6
def trySeq : UInt64 := 8
def getSlice : UInt64 := 19
def byteAt : UInt64 := 26
def tryByteAt : UInt64 := 27
def inoutPass : UInt64 := 1
def firstArgument : UInt64 := 2

theorem direct_dispatch (op : UInt64) :
    direct_read op = true ↔ op = getSeq ∨ op = getSlice ∨ op = byteAt := by
  simp [direct_read, getSeq, getSlice, byteAt, Id.run, pure]
  grind

theorem optional_dispatch (op : UInt64) :
    optional_read op = true ↔ op = trySeq ∨ op = tryByteAt := by
  simp [optional_read, trySeq, tryByteAt, Id.run, pure]
  grind

theorem word_read (ops : Entries) (offset : UInt64) :
    u64_at ops offset = ops[offset.toNat]?.getD 0 := by
  cases h : ops[offset.toNat]? <;> simp [u64_at, Id.run, pure, h]

theorem view_dispatch (op : UInt64) (ops : Entries) (args : UInt64) :
    view_read op ops args = true ↔
      op = trySeq ∧ ops[(args + firstArgument).toNat]? = some inoutPass := by
  have arg : argument_at args 0 = args + firstArgument := by
    simp [argument_at, add, Id.run, pure, firstArgument]
  by_cases hop : op = trySeq
  · subst op
    cases h : ops[(args + firstArgument).toNat]? <;>
      simp [view_read, Id.run, pure, trySeq, word_read, inoutPass, arg, h, -UInt64.toNat_add]
  · unfold trySeq at hop
    simp [view_read, Id.run, pure, hop, trySeq]

def constructorTag : UInt64 := 4
def bindTag : UInt64 := 1
def arityWord : UInt64 := 6
def childWord : UInt64 := 8
def nameWord : UInt64 := 11

def patternResult (ops : Entries) (atWord : UInt64) (entries : Entries) :
    Option (UInt32 × UInt64) :=
  let vid := u64_at ops atWord
  let entry := u64_at entries vid
  if atWord < ops.size.toUInt64 ∧ nameWord < ops.size.toUInt64 - atWord ∧ entry ≠ 0 ∧
    u64_at ops (atWord + 1) = constructorTag ∧
    u64_at ops (atWord + arityWord) = 1 ∧
    u64_at ops (atWord + childWord) = bindTag then
    some (UInt32.ofInt (u64_at ops (atWord + nameWord)).toNat, entry)
  else none

theorem pattern_decoded (ops : Entries) (offset : UInt64) (entries : Entries) :
    element_pattern ops offset entries = patternResult ops offset entries := by
  simp [element_pattern, patternResult, inc, add, n32, nameWord, arityWord, childWord,
    constructorTag, bindTag, Id.run, pure]
  grind

def writeResult (table : Entries) (key : UInt32) (entry : UInt64) : WriteResult :=
  ((), updated table key entry)

def bindResult (table : Entries) (rows : Names) (entries ops : Entries) (offset : UInt64) :=
  let done := «open_$block_bind_read_1»
  let finish := «open_$block_bind_read_6» done
  let put := «open_$block_bind_read_4» writeResult finish
  let miss := «open_$block_bind_read_5» finish
  let find := «open_$block_bind_read_2» resolved put miss
  let skip := «open_$block_bind_read_3» done
  open_bind_read («open_$block_bind_read_0» find skip) table rows entries ops offset

def boundResult (t : Entries) (r : Names) (entries ops : Entries) (offset : UInt64) :=
  match patternResult ops offset entries with
  | some (name, entry) =>
    let i := resolved r name
    if i = missing then t else updated t (UInt32.ofInt i.toNat) entry
  | none => t

theorem bind_executable (t : Entries) (r : Names) (entries ops : Entries) (offset : UInt64) :
    bindResult t r entries ops offset = ((), boundResult t r entries ops offset) := by
  simp [bindResult, boundResult, open_bind_read, «open_$block_bind_read_0»,
    «open_$block_bind_read_1», «open_$block_bind_read_2», «open_$block_bind_read_3»,
    «open_$block_bind_read_4», «open_$block_bind_read_5», «open_$block_bind_read_6»,
    writeResult, pattern_decoded, Id.run, pure, missing]
  cases h : patternResult ops offset entries with
  | none => rfl
  | some p =>
    obtain ⟨x, e⟩ := p
    by_cases eq : resolved r x = missing <;>
      simp [← show missing = 18446744073709551615 from rfl, eq]

-- Each visited row consumes at most seven blocks plus the entry
-- and exit. A new key requires at most one padding step per row.
def bindBudget (rows : Names) := 7 * rows.size + 6

private theorem resolution_ready {r : Names} (x : UInt32) (fits : r.size < UInt64.size)
    {n : Nat} (enough : bindBudget r ≤ n) :
    «slot_of$fuel» (n+3) r x = some (resolved r x) := by
  rw [slot_correct r x fits]
  have bound : first r x ≤ r.size := Array.findIdx_le_size
  simp only [slotCost, searchCost, and_true]
  unfold bindBudget at enough
  split <;> omega

private theorem install_ready {r : Names} {t : Entries} (x : UInt32) (entry : UInt64)
    (fits : t.size < UInt64.size) {n : Nat} (enough : bindBudget r ≤ n)
    (live : resolved r x ≠ missing) :
    let key := UInt32.ofInt (resolved r x).toNat
    «set64$fuel» (n+2) t key entry = some (writeResult t key entry) := by
  have valid : first r x < r.size := by
    by_cases absent : first r x < r.size
    · exact absent
    exact False.elim (live (by simp [resolved, absent]))
  simp only [writeResult, write_exact _ _ _ _ _ fits, and_true]
  unfold writeCost
  unfold bindBudget at enough
  simp [resolved, valid, UInt32.ofInt]
  omega

theorem bind_fuel (t : Entries) (r : Names) (entries ops : Entries) (offset : UInt64)
    (tableFits : t.size < UInt64.size) (namesFit : r.size < UInt64.size)
    (n : Nat) (enough : bindBudget r ≤ n) :
    «bind_read$fuel» (n+6) t r entries ops offset = some (bindResult t r entries ops offset) := by
  rw [bind_executable]
  simp [«bind_read$fuel», «$block_bind_read_0$fuel», pattern_decoded, boundResult]
  cases h : patternResult ops offset entries with
  | none => rfl
  | some p =>
    obtain ⟨x, e⟩ := p
    simp only [«$block_bind_read_2$fuel», resolution_ready x namesFit enough]
    by_cases live : resolved r x = missing
    · simp [live, missing, «$block_bind_read_5$fuel», «$block_bind_read_6$fuel»,
        «$block_bind_read_1$fuel»]
    · simp [show (18446744073709551615:UInt64) = missing from rfl, live,
        «$block_bind_read_4$fuel», install_ready x e tableFits enough live,
        «$block_bind_read_6$fuel», «$block_bind_read_1$fuel», writeResult]

noncomputable def recordResult (c : Code) (t : Entries) (id base index target : UInt32)
    (byte : Bool) :=
  let save := «open_Code::save_element_addr»
    («open_$block_Code::save_element_addr_0» elementAddress (fun state => localCode state true))
  open_save_read («open_$block_save_read_0» save writeResult)
    c t id.toUInt64 base index (element_stride byte) target

private theorem id_roundtrip (id : UInt32) : UInt32.ofInt (Int.ofNat id.toUInt64.toNat) = id := by
  have h := id.toNat_lt
  simp [← UInt32.toNat_inj, UInt32.ofInt]
  omega

theorem record_executable (c : Code) (t : Entries) (id base index target : UInt32) (byte : Bool) :
    recordResult c t id base index target byte =
      ((), saveAddress c base index target byte,
        updated t id (encode_element target (element_stride byte))) := by
  simp only [recordResult, open_save_read, «open_$block_save_read_0», id_roundtrip]
  rfl

theorem record_fuel (c : Code) (t : Entries) (id base index target : UInt32) (byte : Bool)
    (fits : t.size < UInt64.size) (n : Nat) (budget : localBudget ≤ n)
    (enough : writeCost t id ≤ n + 2) :
    «save_read$fuel» (n+3) c t id.toUInt64 base index (element_stride byte) target =
      some (recordResult c t id base index target byte) := by
  have recorded := (write_exact t id (encode_element target (element_stride byte)) (n+2)
    ((), updated t id (encode_element target (element_stride byte))) fits).mpr ⟨enough, rfl⟩
  simp only [«save_read$fuel», id_roundtrip, save_fuel c base index target byte n budget,
    recorded, record_executable]
  rfl

theorem truncated_bind (t : Entries) (r : Names) (entries ops : Entries) (offset : UInt64)
    (truncated : ops.size.toUInt64 ≤ offset ∨ ops.size.toUInt64 - offset ≤ nameWord) :
    bindResult t r entries ops offset = ((), t) := by
  rw [bind_executable]
  simp [boundResult, patternResult]
  grind

structure UnaryPattern (ops : Entries) (offset : UInt64) (id name : UInt32) : Prop where
  start : offset < ops.size.toUInt64
  full : nameWord < ops.size.toUInt64 - offset
  source : u64_at ops offset = id.toUInt64
  constructorRow : u64_at ops (offset + 1) = constructorTag
  unary : u64_at ops (offset + arityWord) = 1
  variableRow : u64_at ops (offset + childWord) = bindTag
  symbol : UInt32.ofInt (u64_at ops (offset + nameWord)).toNat = name

theorem resolve_present {r : Names} {name : UInt32}
    (fits : r.size ≤ UInt32.size) (found : first r name < r.size) :
    resolved r name ≠ missing ∧
    (UInt32.ofInt (resolved r name).toNat).toUInt64 = resolved r name := by
  have h := Nat.lt_of_lt_of_le found fits
  simp [resolved, found, missing, ← UInt64.toNat_inj, UInt32.ofInt, UInt32.size] at *
  omega

theorem unary_recorded {ops : Entries} {offset : UInt64} {id name : UInt32}
    (pat : UnaryPattern ops offset id name) (t : Entries) (target : UInt32) (byte : Bool) :
    let entry := encode_element target (element_stride byte)
    patternResult ops offset (updated t id entry) = some (name, entry) := by
  have get : ∀ v, u64_at (updated t id v) id.toUInt64 = v := by
    intro v
    simp [word_read, updated_slot]
  simp only [patternResult, pat.start, pat.full, pat.source, pat.constructorRow, pat.unary,
    pat.variableRow, pat.symbol, get, (binding_roundtrip target byte).1, ne_eq,
    not_false_eq_true, and_self, ↓reduceIte]

/-- From the actual record and bind block calls to every lane of an access.
The binding is the first matching name in the compiled local table. -/
theorem save_bind_access {ops : Entries} {offset : UInt64} {id name : UInt32}
    (pat : UnaryPattern ops offset id name) (c : Code) (base index target : UInt32) (byte : Bool)
    (values slots : Entries) (r : Names) (locals : LocalValues)
    (fits : values.size < UInt64.size) (slotFits : slots.size < UInt64.size)
    (namesFit : r.size ≤ UInt32.size) (found : first r name < r.size)
    (n m : Nat) (budget : localBudget ≤ n) (write : writeCost values id ≤ n + 2)
    (bind : bindBudget r ≤ m) :
    ∃ code recorded bound bytes after,
      «save_read$fuel» (n+3) c values id.toUInt64 base index (element_stride byte) target =
        some ((), code, recorded) ∧
      «bind_read$fuel» (m+6) slots r recorded ops offset = some ((), bound) ∧
      code.bytes.toList = c.bytes.toList ++ bytes ∧
      (∀ tail, executeSave c.wide locals (bytes ++ tail) = some (after, tail)) ∧
      (∀ i, i ≠ target → after i = locals i) ∧
      ∀ store value lane,
        bindingRequest bound (resolved r name) after c.wide store value lane =
          request c.wide byte (locals base) (locals index) store value lane := by
  have names : r.size < UInt64.size := Nat.lt_of_le_of_lt namesFit (by decide)
  obtain ⟨live, key⟩ := resolve_present namesFit found
  let slot := UInt32.ofInt (resolved r name).toNat
  let entry := encode_element target (element_stride byte)
  let recorded := updated values id entry
  have record := (write_exact values id entry (n+2) ((), recorded) fits).mpr ⟨write, rfl⟩
  have stored : u64_at recorded id.toUInt64 = entry := by
    simp [word_read, recorded, updated_slot]
  have install := install_ready name (u64_at recorded id.toUInt64) slotFits bind live
  obtain ⟨bytes, after, emitted, run, frame, access⟩ :=
    saved_access c base index locals fits slotFits record install
  rw [stored] at access
  rw [key] at access
  refine ⟨saveAddress c base index target byte, recorded, updated slots slot entry, bytes,
    after, ?_, ?_, emitted, run, frame, access⟩
  · rw [record_fuel _ _ _ _ _ _ _ fits n budget write, record_executable]
  · rw [bind_fuel _ _ _ _ _ slotFits names m bind, bind_executable]
    simp only [boundResult, recorded, entry, unary_recorded pat, live, ↓reduceIte, slot]

end Vesper.ElementCorrespondence
