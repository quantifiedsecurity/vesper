import KernelSourceBounds
import KernelLRAT

/-! Binary RUP replay for the fast path in packages/vesper-cert/src/lrat_binary.ves.
The statement is the external literal and offset arrays. The proof bytes supply
only RUP conclusions, hints and deletions. The model uses freshly extracted
production helpers for the varint arithmetic, signed magnitude, initial IDs
and occurrence check. The driver itself models the Vesper loops with lists,
arrays and unbounded indices. Parsing runs ahead of replay so unsuccessful
inputs may be rejected in a different order. This module does not establish
a compiler or ChunkSeq implementation theorem. -/
namespace Vesper.Kernel.NativeRUP
open Vesper.KernelReceipt

private abbrev maxBytes := 16777216
private abbrev maxDigits := 10
private abbrev maxAdditions := 1048576
private abbrev addTag := 'a'.toUInt8
private abbrev deleteTag := 'd'.toUInt8
private abbrev signRadix := 2

private noncomputable def nextWord :=
  sourceVarint Vesper.varint_overflow_bits Vesper.append_varint_digit maxDigits

private noncomputable def words : Nat → List UInt8 → Option (List UInt64 × List UInt8)
  | 0, _ => none
  | fuel+1, input =>
    match nextWord input with
    | none => none
    | some (word, rest) =>
      if word = 0 then some ([], rest)
      else match words fuel rest with
        | none => none
        | some (tail, final) => some (word :: tail, final)

def Field (raw : List UInt8) (v : UInt64) : Prop :=
  raw.length ≤ maxDigits ∧ EncodesWord raw v.toNat

/-- A zero-delimited sequence consumes the terminating field. The suffix
is separate from the bytes belonging to the sequence. -/
inductive Sequence : List UInt8 → List UInt64 → Prop where
  | last {bytes} : Field bytes 0 → Sequence bytes []
  | more {bytes xs v vs} : v ≠ 0 → Field bytes v → Sequence xs vs →
      Sequence (bytes ++ xs) (v :: vs)

private theorem words_spec {fuel : Nat} {input final : List UInt8} {vs : List UInt64}
    (ok : words fuel input = some (vs, final)) :
    ∃ bs, input = bs ++ final ∧ Sequence bs vs := by
  induction fuel generalizing input vs with
  | zero => contradiction
  | succ fuel ih =>
    rw [words] at ok
    split at ok <;> try contradiction
    rename_i v rest got
    obtain ⟨bs, eqn, len, enc⟩ := (SourceBounds.varint_exact maxDigits input rest v).mp got
    split at ok
    next hz =>
      obtain ⟨rfl, rfl⟩ := Prod.mk.inj (Option.some.inj ok)
      exact ⟨bs, eqn, .last (hz ▸ (show Field bs v from ⟨len, enc⟩))⟩
    next nz =>
      split at ok <;> try contradiction
      rename_i tail final' next
      obtain ⟨rfl, rfl⟩ := Prod.mk.inj (Option.some.inj ok)
      obtain ⟨xs, h, seq⟩ := ih next
      exact ⟨bs ++ xs, by rw [eqn, h, List.append_assoc], .more nz ⟨len, enc⟩ seq⟩

inductive Record where
  | add (id : UInt64) (lits hints : List UInt64)
  | erase (ids : List UInt64)

private noncomputable def record (input : List UInt8) : Option (Record × List UInt8) :=
  match input with
  | [] => none
  | tag :: raw =>
    if tag = addTag then
      match nextWord raw with
      | none => none
      | some (code, literals) =>
        if code.toNat % signRadix ≠ 0 then none else
        match words literals.length literals with
        | none => none
        | some (ls, hints) =>
          match words hints.length hints with
          | none => none
          | some (hs, rest) => some (.add (Vesper.signed_magnitude code) ls hs, rest)
    else if tag = deleteTag then
      match words raw.length raw with
      | none => none
      | some (ids, rest) => some (.erase ids, rest)
    else none

inductive WireRecord : List UInt8 → Record → Prop where
  | add {idBytes lits hints code ls hs} : Field idBytes code →
      code.toNat % signRadix = 0 → Sequence lits ls → Sequence hints hs →
      WireRecord (addTag :: (idBytes ++ lits ++ hints))
        (.add (code.toNat / signRadix).toUInt64 ls hs)
  | erase {bytes ids} : Sequence bytes ids → WireRecord (deleteTag :: bytes) (.erase ids)

private theorem record_spec {input rest : List UInt8} {cmd : Record}
    (ok : record input = some (cmd, rest)) :
    ∃ bs, input = bs ++ rest ∧ WireRecord bs cmd := by
  cases input with
  | nil => contradiction
  | cons tag raw =>
    simp only [record] at ok
    split at ok
    next ht =>
      split at ok <;> try contradiction
      rename_i code lits idRead
      split at ok <;> try contradiction
      rename_i even
      split at ok <;> try contradiction
      rename_i ls hs litRead
      split at ok <;> try contradiction
      rename_i hints tail hintRead
      obtain ⟨rfl,rfl⟩ := Prod.mk.inj (Option.some.inj ok)
      obtain ⟨idBytes, eqId, len, enc⟩ := (SourceBounds.varint_exact maxDigits raw lits code).mp idRead
      obtain ⟨a, eqL, lseq⟩ := words_spec litRead
      obtain ⟨b, eqH, hseq⟩ := words_spec hintRead
      have mag : Vesper.signed_magnitude code = (code.toNat / signRadix).toUInt64 := by
        rw [← show (Vesper.signed_magnitude code).toNat = code.toNat / signRadix from
          SourceBounds.signed_magnitude_exact code]
        exact UInt64.ofNat_toNat.symm
      rw [mag]
      exact ⟨_, by simp [ht, eqId, eqL, eqH], .add (code := code) ⟨len,enc⟩ (by simpa using even) lseq hseq⟩
    next =>
      split at ok <;> try contradiction
      rename_i ht
      split at ok <;> try contradiction
      rename_i ids tail erased
      obtain ⟨rfl,rfl⟩ := Prod.mk.inj (Option.some.inj ok)
      obtain ⟨bs, eqn, seq⟩ := words_spec erased
      exact ⟨deleteTag :: bs, by rw [ht, eqn]; rfl, .erase seq⟩

private noncomputable def records : Nat → List UInt8 → Option (List Record)
  | _, [] => some []
  | 0, _ :: _ => none
  | n+1, b::bs =>
    match record (b::bs) with
    | none => none
    | some (cmd, more) => (records n more).map (cmd :: ·)

/-- Contiguous binary grammar, ending exactly at a record boundary. -/
inductive WireStream : List UInt8 → List Record → Prop where
  | done : WireStream [] []
  | cons {bs cmd more rest} : WireRecord bs cmd → WireStream more rest →
      WireStream (bs ++ more) (cmd :: rest)

private theorem records_spec {fuel input result} (ok : records fuel input = some result) :
    WireStream input result := by
  induction fuel generalizing input result with
  | zero =>
    cases input with
    | nil => obtain rfl := Option.some.inj ok; exact .done
    | cons => contradiction
  | succ n ih =>
    cases input with
    | nil => obtain rfl := Option.some.inj ok; exact .done
    | cons hd tail =>
      rw [records] at ok
      split at ok <;> try contradiction
      rename_i cmd more read
      obtain ⟨rest, got, rfl⟩ := Option.map_eq_some_iff.mp ok
      obtain ⟨bs, eqn, parsed⟩ := record_spec read
      rw [eqn]
      exact .cons parsed (ih got)

/-- The loop in clause_index is a lower-bound search. The end comparisons
still validate the returned ID independently of the search. -/
private def lowerBound (ids : Array UInt64) (target : UInt64) (lo hi : Nat) : Nat :=
  if _h : lo < hi then
    let mid := lo + (hi - lo) / 2
    if ids[mid]?.getD 0 < target then lowerBound ids target (mid+1) hi
    else lowerBound ids target lo mid
  else lo
termination_by hi - lo
decreasing_by all_goals omega

private def findSlot (ids : Array UInt64) (target : UInt64) : Nat :=
  let i := lowerBound ids target 0 ids.size
  if i < ids.size && ids[i]?.getD 0 == target then i else ids.size

def lookup (ids : Array UInt64) (active : Array Bool) (code : UInt64) : Option Nat :=
  let i := findSlot ids (Vesper.signed_magnitude code)
  if code.toNat % signRadix = 0 ∧ active[i]?.getD false then some i else none

theorem lookup_live {ids active code i} (size : active.size = ids.size)
    (found : lookup ids active code = some i) :
    i < ids.size ∧ ids[i]? = some (code.toNat / signRadix).toUInt64 ∧
      active[i]? = some true ∧ code.toNat % signRadix = 0 := by
  unfold lookup at found
  dsimp only at found
  split at found <;> try contradiction
  rename_i guard
  obtain rfl := Option.some.inj found
  unfold findSlot at guard ⊢
  dsimp only at guard ⊢
  split
  next hit =>
    obtain ⟨bound, matchId⟩ := Bool.and_eq_true_iff.mp hit
    have lt := of_decide_eq_true bound
    have live := guard.2
    rw [ite_eq_left hit] at live
    have eq : Vesper.signed_magnitude code = (code.toNat / signRadix).toUInt64 := by
      rw [← show (Vesper.signed_magnitude code).toNat = code.toNat / signRadix from
        SourceBounds.signed_magnitude_exact code]
      exact UInt64.ofNat_toNat.symm
    rw [Array.getElem?_eq_getElem lt] at matchId
    refine ⟨lt, ?_, ?_, guard.1⟩
    · rw [Array.getElem?_eq_getElem lt]
      exact congrArg some ((eq_of_beq matchId).trans eq)
    rw [Array.getElem?_eq_getElem (show _ < active.size by omega)] at live ⊢
    exact congrArg some live
  next miss =>
    rw [ite_eq_right miss, Array.getElem?_eq_none (Nat.le_of_eq size)] at guard
    exact False.elim (Bool.noConfusion guard.2)

def erase (ids : Array UInt64) (active : Array Bool) : List UInt64 → Option (Array Bool)
  | [] => some active
  | code :: rest =>
    match lookup ids active code with
    | none => none
    | some i => erase ids (active.setIfInBounds i false) rest

theorem erase_spec {ids active active' codes} (size : active.size = ids.size)
    (ok : erase ids active codes = some active') :
    active'.size = ids.size ∧
    (∀ i : Nat, active'[i]? = some true → active[i]? = some true) ∧
    (∀ code ∈ codes, lookup ids active' code = none) := by
  induction codes generalizing active with
  | nil =>
    obtain rfl := Option.some.inj ok
    exact ⟨size, fun _ h => h, by simp⟩
  | cons code rest ih =>
    rw [erase] at ok
    split at ok <;> try contradiction
    rename_i i hit
    obtain ⟨lt, _, _, _⟩ := lookup_live size hit
    obtain ⟨size', subset, deleted⟩ := ih (by simpa using size) ok
    have slot : findSlot ids (Vesper.signed_magnitude code) = i := by
      unfold lookup at hit
      dsimp only at hit
      split at hit <;> try contradiction
      exact Option.some.inj hit
    refine ⟨size', ?_, ?_⟩
    · intro j live
      have before := subset j live
      by_cases eq : j = i
      · subst j
        simp [show i < active.size by omega] at before
      · simpa [Array.getElem?_setIfInBounds, eq, Ne.symm eq] using before
    · intro item member
      rcases List.mem_cons.mp member with rfl | later
      · have off : active'[i]?.getD false = false := by
          apply Bool.eq_false_iff.mpr
          intro on
          have revived : active'[i]? = some true := by
            cases state : active'[i]? with
            | none => simp [state] at on
            | some b => simpa [state] using on
          have before := subset i revived
          simp [show i < active.size by omega] at before
        simp [lookup, slot, off]
      · exact deleted item later

private def flat (ls : Array UInt64) (os : List UInt64) : List RUP.Clause :=
  (os.zip os.tail).map fun (lo, hi) =>
    (ls.extract lo.toNat hi.toNat).toList.map LRAT.literal

private theorem flat_append (ls c : Array UInt64) (os : List UInt64)
    (ends : os.getLast?.map UInt64.toNat = some ls.size)
    (bounded : ∀ v ∈ os, v.toNat ≤ ls.size)
    (fits : ls.size + c.size < 2^64) :
    flat (ls ++ c) (os ++ [(ls.size + c.size).toUInt64]) =
      flat ls os ++ [c.toList.map LRAT.literal] := by
  induction os with
  | nil => contradiction
  | cons x xs ih =>
    cases xs with
    | nil =>
      have lo : x.toNat = ls.size := Option.some.inj ends
      have hi : (ls.size + c.size).toUInt64.toNat = ls.size + c.size := Nat.mod_eq_of_lt fits
      simp only [flat, List.cons_append, List.nil_append, List.tail_cons, List.zip_cons_cons,
        List.map_cons, lo, hi, Array.extract_append_right]
      simp
    | cons y ys =>
      rw [List.getLast?_cons_cons] at ends
      have tail := ih ends (fun v hv => bounded v (List.mem_cons_of_mem _ hv))
      have keep : (ls ++ c).extract x.toNat y.toNat = ls.extract x.toNat y.toNat := by
        rw [Array.extract_append, Nat.sub_eq_zero_of_le (bounded y (by simp))]
        simp
      simp only [flat, List.cons_append, List.tail_cons, List.zip_cons_cons, List.map_cons, keep]
        at tail ⊢
      rw [tail]

/-- The native database extends the literal buffer and pushes one offset.
This is exactly one dense clause push, including for an empty conclusion. -/
theorem append_rup_exact (ls os c : Array UInt64)
    (ends : os.toList.getLast?.map UInt64.toNat = some ls.size)
    (bounded : ∀ v ∈ os.toList, v.toNat ≤ ls.size)
    (fits : ls.size + c.size < 2^64) :
    LRAT.clauses (ls ++ c) (os.push (ls.size + c.size).toUInt64) =
      LRAT.clauses ls os ++ [c.toList.map LRAT.literal] := by
  have claim := flat_append ls c os.toList ends bounded fits
  simp only [flat, List.zip_eq_zipWith, List.zipWith_eq_zipWithTR, ← Array.toList_push] at claim
  exact claim

structure State where
  db : Array RUP.Clause
  ids : Array UInt64
  active : Array Bool
  previous : UInt64
  complete : Bool

def init (ls os : Array UInt64) : State :=
  let db := (LRAT.clauses ls os).toArray
  let n := os.size - 1
  ⟨db, ((List.range n).map fun i => Vesper.input_clause_id i.toUInt64).toArray,
    Array.replicate n true, n.toUInt64, false⟩

private abbrev slots (s : State) (hs : List UInt64) :=
  hs.mapM (lookup s.ids s.active)

/-- The candidate is checked before any database extension. Inactive IDs
remain in the database but cannot be resolved for a new hint. -/
private noncomputable def step (originals : Nat) (s : State) : Record → Option State
  | .erase codes =>
    (erase s.ids s.active codes).map (fun active => {s with active})
  | .add id lits hs =>
    if id ≤ s.previous ∨ s.ids.size - originals ≥ maxAdditions ∨
        ¬lits.all (fun w => w.toNat ≥ signRadix) then none
    else
      match slots s hs with
      | none => none
      | some hints =>
        let c := lits.map LRAT.literal
        if RUP.sourceCheck Vesper.rup_occurrence_allowed s.db c hints then
          some ⟨s.db.push c, s.ids.push id, s.active.push true, id, lits.isEmpty⟩
        else none

noncomputable def replay (originals : Nat) (s : State) :
    List Record → Option State
  | [] => some s
  | cmd :: rest =>
    match step originals s cmd with
    | none => none
    | some next => replay originals next rest

private def validDatabase (ls os : Array UInt64) : Bool :=
  os[0]? == some 0 && os.back?.map UInt64.toNat == some ls.size &&
    (os.toList.zip os.toList.tail).all (fun (lo,hi) => lo ≤ hi) &&
    ls.all (fun lit => lit.toNat ≥ signRadix)

noncomputable def check (ls os : Array UInt64) (raw : ByteArray) : Bool :=
  raw.size ≤ maxBytes && validDatabase ls os &&
    match records raw.size raw.data.toList with
    | none => false
    | some commands =>
      match replay (os.size-1) (init ls os) commands with
      | none => false
      | some final => final.complete

private structure Preserves (a : Nat → Bool) (s : State) : Prop where
  aligned : s.active.size = s.ids.size
  holds : ∀ c ∈ s.db, RUP.holds a c
  incomplete : s.complete = false

private theorem step_preserves {a s} (inv : Preserves a s) {originals cmd t}
    (ok : step originals s cmd = some t) : Preserves a t := by
  cases cmd with
  | erase codes =>
    obtain ⟨active, erased, rfl⟩ := Option.map_eq_some_iff.mp ok
    exact ⟨(erase_spec inv.aligned erased).1, inv.holds, inv.incomplete⟩
  | add id lits hs =>
    simp only [step] at ok
    split at ok <;> try contradiction
    split at ok <;> try contradiction
    split at ok <;> try contradiction
    rename_i accepted
    have checked := SourceBounds.rup_sound accepted a inv.holds
    obtain rfl := Option.some.inj ok
    refine ⟨by simp [inv.aligned], ?_, ?_⟩
    · intro c hc
      exact (Array.mem_push.mp hc).elim (inv.holds c) (fun h => h.symm ▸ checked)
    · cases lits with
      | nil => simp [RUP.holds] at checked
      | cons => rfl

private theorem replay_preserves {a s} (inv : Preserves a s) {originals cmds t}
    (ok : replay originals s cmds = some t) : Preserves a t := by
  induction cmds generalizing s with
  | nil => obtain rfl := Option.some.inj ok; exact inv
  | cons cmd cmds ih =>
    rw [replay] at ok
    split at ok <;> try contradiction
    rename_i mid first
    exact ih (step_preserves inv first) ok

/-- All accepted bytes are consumed by a contiguous sequence of records.
Every varint is a canonical base-128 word of at most ten bytes. -/
theorem check_trace {ls os bytes} (ok : check ls os bytes = true) :
    ∃ cmds final, WireStream bytes.data.toList cmds ∧
      replay (os.size-1) (init ls os) cmds = some final ∧ final.complete = true := by
  unfold check at ok
  have result := (Bool.and_eq_true_iff.mp ok).2
  split at result <;> try contradiction
  rename_i cmds parsed
  split at result <;> try contradiction
  rename_i final accepted
  exact ⟨cmds, final, records_spec parsed, accepted, result⟩

/-- A successful replay refutes the exact caller-supplied formula, even
with sparse IDs, arbitrary deletions or adversarial proof bytes. -/
theorem check_sound {ls os bytes} (ok : check ls os bytes = true)
    (a : Nat → Bool) : LRAT.evalFlat ls os a = false := by
  apply Bool.eq_false_iff.mpr
  intro sat
  have initial : Preserves a (init ls os) := by
    refine ⟨by simp [init], ?_, rfl⟩
    intro c hc
    have member : c ∈ LRAT.clauses ls os := by simpa [init] using hc
    simpa [RUP.holds] using List.all_eq_true.mp sat c member
  obtain ⟨_, _, _, done, complete⟩ := check_trace ok
  exact Bool.noConfusion ((replay_preserves initial done).incomplete.symm.trans complete)

-- Matching production replay tests. The sparse pair encodes IDs 2^32
-- and 2^32 + 1. All judgments below reduce in Lean's kernel.
example : check #[2,3] #[0,1,2] ⟨#[97,6,0,2,4,0]⟩ = true := by decide +kernel
example : check #[2,3] #[0,1,2] ⟨#[97,6,0,2,4,0,100]⟩ = false := by decide +kernel
example : check #[2,3] #[0,1,2] ⟨#[97,6,0,2,4,128,0]⟩ = false := by decide +kernel
example : check #[2,3] #[0,1,2] ⟨#[100,2,0,97,6,0,2,4,0]⟩ = false := by decide +kernel
example : check #[2,3] #[0,1,2] ⟨#[100,2,2,0,97,6,0,2,4,0]⟩ = false := by decide +kernel
example : check #[2,4,3,5] #[0,2,3,4]
    ⟨#[97,20,4,0,2,4,0,100,4,0,97,40,0,20,6,0]⟩ = true := by decide +kernel
example : check #[2,4,3,5] #[0,2,3,4]
    ⟨#[97,20,4,0,2,4,0,100,20,0,97,40,0,20,6,0]⟩ = false := by decide +kernel
example : check #[2,4,3,5] #[0,2,3,4]
    ⟨#[97,128,128,128,128,32,4,0,2,4,0,97,130,128,128,128,32,0,128,128,128,128,32,6,0]⟩ = true := by
  decide +kernel

/-- info: 'Vesper.Kernel.NativeRUP.check_trace' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms check_trace

/-- info: 'Vesper.Kernel.NativeRUP.check_sound' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms check_sound

-- The history table is not compacted on deletion. Its physical indices
-- must therefore stay aligned with both the proof database and the live
-- flags. The upper bound is the last ID, not the number of clauses.
def idAt (ids : Array UInt64) (i : Nat) := (ids[i]?.getD 0).toNat

def Increasing (ids : Array UInt64) : Prop :=
  ∀ i j, i < j → j < ids.size → idAt ids i < idAt ids j

structure History (s : State) : Prop where
  database : s.db.size = s.ids.size
  flags : s.active.size = s.ids.size
  increasing : Increasing s.ids
  bounds : ∀ i, i < s.ids.size → 0 < idAt s.ids i ∧ idAt s.ids i ≤ s.previous.toNat

private theorem clause_count (ls os : Array UInt64) :
    (LRAT.clauses ls os).length = os.size - 1 := by
  have count : (flat ls os.toList).length = os.size - 1 := by
    simp [flat]
  simp only [flat, List.zip_eq_zipWith, List.zipWith_eq_zipWithTR] at count
  exact count

-- The length of a Vesper offset array is a machine word. Abstract Lean
-- arrays have no such bound. Only initialization needs this hypothesis.
theorem initial_history (ls os : Array UInt64) (fits : os.size - 1 < UInt64.size) :
    History (init ls os) := by
  have size : (init ls os).ids.size = os.size - 1 := by simp [init]
  have address (i : Nat) (h : i < (init ls os).ids.size) :
      idAt (init ls os).ids i = i + 1 := by
    rw [size] at h
    have num : i.toUInt64.toNat = i := Nat.mod_eq_of_lt (by omega : i < UInt64.size)
    have room : i.toUInt64.toNat + 1 < UInt64.size := by omega
    have slot := SourceBounds.input_clause_id_exact i.toUInt64 room
    rw [num] at slot
    rw [idAt, Array.getElem?_eq_getElem (show i < (init ls os).ids.size by omega)]
    simp only [init, List.getElem_toArray, List.getElem_map, List.getElem_range,
      Option.getD_some, slot]
  refine ⟨by simp [init, clause_count], by simp [init], ?_, ?_⟩
  · intro i j ij hj
    rw [address i (Nat.lt_trans ij hj), address j hj]
    omega
  · intro i hi
    rw [address i hi]
    have previous : (init ls os).previous.toNat = os.size - 1 := Nat.mod_eq_of_lt fits
    omega

private theorem push_old {ids : Array UInt64} {i : Nat} (h : i < ids.size) (id : UInt64) :
    idAt (ids.push id) i = idAt ids i := by
  simp [idAt, Array.getElem?_push, Nat.ne_of_lt h]

private theorem push_last (ids : Array UInt64) (id : UInt64) :
    idAt (ids.push id) ids.size = id.toNat := by
  simp [idAt]

theorem History.push {s : State} (h : History s) {id : UInt64} (fresh : s.previous < id)
    (c : RUP.Clause) (finished : Bool) :
    History ⟨s.db.push c, s.ids.push id, s.active.push true, id, finished⟩ := by
  have next := UInt64.lt_iff_toNat_lt.mp fresh
  refine ⟨by simp [h.database], by simp [h.flags], ?_, ?_⟩
  · intro i j ij hj
    change j < (s.ids.push id).size at hj
    rw [Array.size_push] at hj
    change idAt (s.ids.push id) i < idAt (s.ids.push id) j
    have before : i < s.ids.size := by omega
    rw [push_old before]
    by_cases endIndex : j = s.ids.size
    · rw [endIndex, push_last]
      exact Nat.lt_of_le_of_lt (h.bounds i before).2 next
    · have prior : j < s.ids.size := by omega
      rw [push_old prior]
      exact h.increasing i j ij prior
  · intro i hi
    change i < (s.ids.push id).size at hi
    rw [Array.size_push] at hi
    change 0 < idAt (s.ids.push id) i ∧ idAt (s.ids.push id) i ≤ id.toNat
    by_cases endIndex : i = s.ids.size
    · rw [endIndex, push_last]
      omega
    · have prior : i < s.ids.size := by omega
      rw [push_old prior]
      obtain ⟨pos, upper⟩ := h.bounds i prior
      omega

private theorem history_step {originals s cmd t} (inv : History s)
    (ok : step originals s cmd = some t) : History t := by
  cases cmd with
  | erase codes =>
    obtain ⟨active, erased, rfl⟩ := Option.map_eq_some_iff.mp ok
    exact ⟨inv.database, (erase_spec inv.flags erased).1, inv.increasing, inv.bounds⟩
  | add id lits hs =>
    simp only [step] at ok
    split at ok <;> try contradiction
    rename_i allowed
    have fresh : s.previous < id := by
      apply UInt64.lt_iff_toNat_lt.mpr
      apply Nat.lt_of_not_ge
      exact fun h => allowed (.inl (UInt64.le_iff_toNat_le.mpr h))
    split at ok <;> try contradiction
    split at ok <;> try contradiction
    obtain rfl := Option.some.inj ok
    exact inv.push fresh _ _

theorem replay_history {originals s cmds t} (inv : History s)
    (ok : replay originals s cmds = some t) : History t := by
  induction cmds generalizing s with
  | nil => obtain rfl := Option.some.inj ok; exact inv
  | cons cmd cmds ih =>
    rw [replay] at ok
    split at ok <;> try contradiction
    rename_i next first
    exact ih (history_step inv first) ok

-- An existing target may equal the exclusive high endpoint after a
-- left turn. Keep that endpoint in the search invariant until lo = hi.
private theorem lowerBound_present {ids : Array UInt64} (sorted : Increasing ids)
    {i lo hi : Nat} (index : i < ids.size)
    (before : lo ≤ i) (within : i ≤ hi) (endAt : hi ≤ ids.size) :
    lowerBound ids (ids[i]?.getD 0) lo hi = i := by
  rw [lowerBound]
  split
  · let mid := lo + (hi - lo) / 2
    have middle : lo ≤ mid ∧ mid < hi := by unfold mid; omega
    dsimp only
    split
    · rename_i less
      have lt : idAt ids mid < idAt ids i := UInt64.lt_iff_toNat_lt.mp less
      have start : mid + 1 ≤ i := by
        by_cases h : i < mid
        · have reverse := sorted i mid h (by omega)
          omega
        · have ne : mid ≠ i := by intro same; rw [same] at lt; omega
          omega
      exact lowerBound_present sorted index start within endAt
    · rename_i notLess
      have upper : i ≤ mid := by
        apply Nat.le_of_not_gt
        exact fun h => notLess (UInt64.lt_iff_toNat_lt.mpr (sorted mid i h index))
      exact lowerBound_present sorted index before upper (by omega)
  · omega
termination_by hi - lo
decreasing_by all_goals omega

-- The condition on the sign bit excludes negative RAT hints. For every
-- nonnegative hint the parser can ask about, lookup is complete as well
-- as sound. Inactive historical entries cannot mask a live duplicate.
theorem lookup_exact {s : State} (history : History s) (code : UInt64) (i : Nat) :
    lookup s.ids s.active code = some i ↔
      i < s.ids.size ∧ s.ids[i]? = some (code.toNat / signRadix).toUInt64 ∧
      s.active[i]? = some true ∧ code.toNat % signRadix = 0 := by
  refine ⟨lookup_live history.flags, ?_⟩
  rintro ⟨index, key, live, positive⟩
  have wanted : Vesper.signed_magnitude code = s.ids[i]?.getD 0 := by
    rw [key, ← show (Vesper.signed_magnitude code).toNat = code.toNat / signRadix from
      SourceBounds.signed_magnitude_exact code]
    exact UInt64.ofNat_toNat.symm
  have position : findSlot s.ids (Vesper.signed_magnitude code) = i := by
    unfold findSlot
    rw [wanted, lowerBound_present history.increasing index (Nat.zero_le _) (Nat.le_of_lt index)
      (Nat.le_refl _)]
    simp [index]
  simp [lookup, position, live, positive]

theorem lookup_miss {s : State} (history : History s) (code : UInt64)
    (positive : code.toNat % signRadix = 0) :
    lookup s.ids s.active code = none ↔
      ∀ i : Nat, s.active[i]? = some true →
        s.ids[i]? ≠ some (code.toNat / signRadix).toUInt64 := by
  constructor
  · intro absent i live key
    obtain ⟨bound, _⟩ := Array.getElem?_eq_some_iff.mp key
    have someIndex := (lookup_exact history code i).mpr ⟨bound, key, live, positive⟩
    rw [absent] at someIndex
    contradiction
  · intro absent
    cases found : lookup s.ids s.active code with
    | none => rfl
    | some i =>
      obtain ⟨_, key, live, _⟩ := (lookup_exact history code i).mp found
      exact False.elim (absent i live key)

theorem check_history {ls os bytes} (fits : os.size - 1 < UInt64.size)
    (ok : check ls os bytes = true) :
    ∃ cmds final, WireStream bytes.data.toList cmds ∧
      replay (os.size-1) (init ls os) cmds = some final ∧ final.complete = true ∧ History final := by
  obtain ⟨cmds, final, wire, run, done⟩ := check_trace ok
  exact ⟨cmds, final, wire, run, done, replay_history (initial_history ls os fits) run⟩

theorem history_at_prefix {originals s t} (inv : History s) (first rest : List Record)
    (run : replay originals s (first ++ rest) = some t) :
    ∃ mid, replay originals s first = some mid ∧ History mid ∧ replay originals mid rest = some t := by
  induction first generalizing s with
  | nil => exact ⟨s, rfl, inv, run⟩
  | cons cmd first ih =>
    rw [List.cons_append, replay] at run
    split at run <;> try contradiction
    rename_i next transition
    obtain ⟨mid, steps, good, done⟩ := ih (history_step inv transition) run
    refine ⟨mid, ?_, good, done⟩
    rw [replay, transition]
    exact steps

private theorem same_slot {s : State} (h : History s) {x y : UInt64} {i : Nat}
    (hx : lookup s.ids s.active x = some i) (hy : lookup s.ids s.active y = some i) : x = y := by
  obtain ⟨_, keyX, _, signX⟩ := lookup_live h.flags hx
  obtain ⟨_, keyY, _, signY⟩ := lookup_live h.flags hy
  have mag := congrArg UInt64.toNat (Option.some.inj (keyX.symm.trans keyY))
  have small (z : UInt64) : (z.toNat / signRadix).toUInt64.toNat = z.toNat / signRadix :=
    Nat.mod_eq_of_lt (Nat.lt_of_le_of_lt (Nat.div_le_self ..) z.toNat_lt)
  rw [small, small] at mag
  unfold signRadix at signX signY mag
  apply UInt64.toNat_inj.mp
  omega

-- Exact deletion frame. An accepted deletion disables precisely the named
-- hints. Every unrelated successful lookup keeps its original slot.
theorem erase_exact {s : State} (h : History s) {flags codes}
    (ok : erase s.ids s.active codes = some flags) (code : UInt64) (i : Nat) :
    lookup s.ids flags code = some i ↔
      lookup s.ids s.active code = some i ∧ code ∉ codes := by
  constructor
  · intro found
    obtain ⟨len, subset, gone⟩ := erase_spec h.flags ok
    obtain ⟨bound, key, live, sign⟩ := lookup_live len found
    refine ⟨(lookup_exact h code i).mpr ⟨bound, key, subset i live, sign⟩, ?_⟩
    exact fun mem => by rw [gone code mem] at found; contradiction
  · induction codes generalizing s with
    | nil => obtain rfl := Option.some.inj ok; exact And.left
    | cons x xs ih =>
      rintro ⟨found, other⟩
      rw [erase] at ok
      split at ok <;> try contradiction
      rename_i j hit
      have ne : i ≠ j := by
        intro eq
        subst j
        exact other (List.mem_cons.mpr (.inl (same_slot h found hit)))
      have next : History {s with active := s.active.setIfInBounds j false} :=
        ⟨h.database, by simp [h.flags], h.increasing, h.bounds⟩
      apply ih next ok
      refine ⟨(lookup_exact next code i).mpr ?_, fun mem => other (List.mem_cons_of_mem x mem)⟩
      obtain ⟨bound, key, live, sign⟩ := lookup_live h.flags found
      exact ⟨bound, key, by simpa [Array.getElem?_setIfInBounds, ne, Ne.symm ne] using live, sign⟩

-- In particular, duplicate deletions are rejected, even if each hint
-- initially resolves. Distinct live hints can be removed in any order.
theorem erase_accepts {s : State} (h : History s) (codes : List UInt64) :
    (∃ flags, erase s.ids s.active codes = some flags) ↔
    codes.Nodup ∧ ∀ c ∈ codes, ∃ i, lookup s.ids s.active c = some i := by
  induction codes generalizing s with
  | nil => exact ⟨fun _ => ⟨.nil, by simp⟩, fun _ => ⟨_, rfl⟩⟩
  | cons x xs ih =>
    cases hit : lookup s.ids s.active x with
    | none => simp [erase, hit]
    | some j =>
      let next := {s with active := s.active.setIfInBounds j false}
      have hist : History next := ⟨h.database, by simp [next, h.flags], h.increasing, h.bounds⟩
      have one : erase s.ids s.active [x] = some next.active := by simp [erase, hit, next]
      simp only [erase, hit, List.nodup_cons, List.forall_mem_cons]
      change (∃ flags, erase next.ids next.active xs = some flags) ↔ _
      rw [ih hist]
      constructor
      · rintro ⟨distinct, live⟩
        refine ⟨⟨?_, distinct⟩, ⟨j, rfl⟩, ?_⟩
        · intro mem
          obtain ⟨i, ok⟩ := live x mem
          exact ((erase_exact h one x i).mp ok).2 (by simp)
        · intro c mem
          obtain ⟨i, ok⟩ := live c mem
          exact ⟨i, ((erase_exact h one c i).mp ok).1⟩
      · rintro ⟨⟨fresh, distinct⟩, _, live⟩
        refine ⟨distinct, ?_⟩
        intro c mem
        obtain ⟨i, ok⟩ := live c mem
        have ne : c ≠ x := fun eq => fresh (eq ▸ mem)
        exact ⟨i, (erase_exact h one c i).mpr ⟨ok, by simp [ne]⟩⟩

-- Search by sparse ID, keeping the higher ID after deleting the middle one.
example : lookup #[1, 10, 42] #[true, true, true] 20 = some 1 ∧
    lookup #[1, 10, 42] #[true, false, true] 20 = none ∧
    lookup #[1, 10, 42] #[true, false, true] 84 = some 2 ∧
    lookup #[1, 10, 42] #[true, true, true] 21 = none := by decide +kernel

-- Duplicate IDs would defeat completeness even with aligned arrays.
example : lookup #[10, 10] #[false, true] 20 = none ∧
    (#[10, 10] : Array UInt64)[1]? = some 10 ∧ #[false, true][1]? = some true := by decide +kernel
example : check #[2,3] #[0,1,2] ⟨#[97,4,0,2,4,0]⟩ = false := by decide +kernel

/-- info: 'Vesper.Kernel.NativeRUP.check_history' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms check_history

/-- info: 'Vesper.Kernel.NativeRUP.history_at_prefix' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms history_at_prefix

/-- info: 'Vesper.Kernel.NativeRUP.lookup_exact' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms lookup_exact

/-- info: 'Vesper.Kernel.NativeRUP.lookup_miss' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms lookup_miss

/-- info: 'Vesper.Kernel.NativeRUP.erase_exact' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms erase_exact

/-- info: 'Vesper.Kernel.NativeRUP.erase_accepts' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms erase_accepts

end Vesper.Kernel.NativeRUP

/-!
Binary RUP reference scope. The external criterion uses only the original
clause count and the preceding records. A clause ID deleted at one boundary
cannot become usable at a later boundary, even across sparse additions.
-/
namespace Vesper.Kernel.NativeRUP
open Vesper.KernelReceipt

private theorem add_shape {n s id lits hs t}
    (ok : replay n s [.add id lits hs] = some t) :
    s.previous < id ∧ t.ids = s.ids.push id ∧ t.active = s.active.push true ∧
    t.previous = id ∧ ∃ indices, hs.mapM (lookup s.ids s.active) = some indices := by
  rw [replay] at ok
  split at ok <;> try contradiction
  rename_i next add
  simp only [step, slots] at add
  split at add <;> try contradiction
  rename_i valid
  split at add <;> try contradiction
  rename_i indices read
  split at add <;> try contradiction
  obtain rfl := Option.some.inj add
  obtain rfl := Option.some.inj ok
  refine ⟨?_, rfl, rfl, rfl, indices, read⟩
  exact UInt64.lt_iff_toNat_lt.mpr
    (Nat.lt_of_not_ge fun h => valid (.inl (UInt64.le_iff_toNat_le.mpr h)))

private theorem erase_shape {n s codes t}
    (ok : replay n s [.erase codes] = some t) :
    t.ids = s.ids ∧ t.previous = s.previous ∧ erase s.ids s.active codes = some t.active := by
  rw [replay] at ok
  split at ok <;> try contradiction
  rename_i next del
  obtain ⟨flags, success, rfl⟩ := Option.map_eq_some_iff.mp del
  obtain rfl := Option.some.inj ok
  exact ⟨rfl, rfl, success⟩

def Record.references : Record → List UInt64
  | .add _ _ hints => hints
  | .erase ids => ids

def Record.deletions : Record → List UInt64
  | .add .. => []
  | .erase ids => ids

private theorem live_hints {s : State} {hs is}
    (ok : List.mapM (lookup s.ids s.active) hs = some is) :
    ∀ code ∈ hs, ∃ i, lookup s.ids s.active code = some i := by
  induction hs generalizing is with
  | nil => simp
  | cons x xs ih =>
    rw [List.mapM_cons] at ok
    cases hx : lookup s.ids s.active x with
    | none => simp [hx] at ok
    | some i =>
      cases tail : List.mapM (lookup s.ids s.active) xs with
      | none => simp [hx, tail] at ok
      | some slots =>
        exact List.forall_mem_cons.mpr ⟨⟨i, hx⟩, ih tail⟩

theorem reference_live {s t : State} {n r} (inv : History s)
    (ok : replay n s [r] = some t) :
    ∀ code ∈ r.references, ∃ i, lookup s.ids s.active code = some i := by
  cases r with
  | add id ls hs =>
    obtain ⟨_, _, _, _, _, read⟩ := add_shape ok
    exact live_hints (s := s) read
  | erase codes =>
    exact ((erase_accepts inv codes).mp ⟨_, (erase_shape ok).2.2⟩).2

private def magnitude (code : UInt64) := code.toNat / signRadix

private structure Blocked (s : State) (code : UInt64) : Prop where
  old : magnitude code ≤ s.previous.toNat
  absent : lookup s.ids s.active code = none

private theorem live_bounded {s : State} {code i} (inv : History s)
    (hit : lookup s.ids s.active code = some i) :
    magnitude code ≤ s.previous.toNat := by
  obtain ⟨inside, key, _, _⟩ := lookup_live inv.flags hit
  have bound := (inv.bounds i inside).2
  rw [idAt, key, Option.getD_some] at bound
  have exactMag : (magnitude code).toUInt64.toNat = magnitude code :=
    Nat.mod_eq_of_lt (Nat.lt_of_le_of_lt (Nat.div_le_self ..) code.toNat_lt)
  exact exactMag ▸ bound

private theorem freshly_blocked {s t : State} {n r code} (inv : History s)
    (ok : replay n s [r] = some t) (removed : code ∈ r.deletions) :
    Blocked t code := by
  cases r with
  | add => contradiction
  | erase codes =>
    obtain ⟨ids, prev, del⟩ := erase_shape ok
    obtain ⟨i, hit⟩ := reference_live inv ok code removed
    exact ⟨prev.symm ▸ live_bounded inv hit, by rw [ids]; exact (erase_spec inv.flags del).2.2 code removed⟩

private abbrev Live (s : State) (code : UInt64) :=
  ∃ i, lookup s.ids s.active code = some i

def Introduced (r : Record) (code : UInt64) : Prop :=
  match r with
  | .add id _ _ => code.toNat = id.toNat + id.toNat
  | .erase _ => False

private theorem intro_iff (code id : UInt64) (ls hs) :
    Introduced (.add id ls hs) code ↔
      id = (magnitude code).toUInt64 ∧ code.toNat % signRadix = 0 := by
  have exactMag : (magnitude code).toUInt64.toNat = magnitude code :=
    Nat.mod_eq_of_lt (Nat.lt_of_le_of_lt (Nat.div_le_self ..) code.toNat_lt)
  change (code.toNat = id.toNat + id.toNat) ↔ _
  rw [← UInt64.toNat_inj, exactMag]
  unfold magnitude signRadix
  omega

private theorem live_step {n s t r} (inv : History s) (ok : replay n s [r] = some t)
    (code : UInt64) :
    Live t code ↔ (Live s code ∨ Introduced r code) ∧ code ∉ r.deletions := by
  cases r with
  | erase codes =>
    obtain ⟨ids, _, del⟩ := erase_shape ok
    simp only [Live, ids, erase_exact inv del, Introduced, or_false, Record.deletions,
      exists_and_right]
  | add id lits hs =>
    obtain ⟨_, ids, flags, _, _⟩ := add_shape ok
    have next := replay_history inv ok
    simp only [Record.deletions, List.not_mem_nil, not_false_eq_true, and_true, intro_iff]
    constructor
    · rintro ⟨i, hit⟩
      obtain ⟨inside, key, active, even⟩ := lookup_live next.flags hit
      rw [ids, Array.size_push] at inside
      rw [ids] at key
      rw [flags] at active
      by_cases last : i = s.ids.size
      · subst i
        rw [Array.getElem?_push_size] at key
        exact .inr ⟨Option.some.inj key, even⟩
      · have old : i < s.ids.size := by omega
        exact .inl ⟨i, (lookup_exact inv code i).mpr
          ⟨old, by simpa [Array.getElem?_push, last] using key,
            by simpa [Array.getElem?_push, inv.flags, last] using active, even⟩⟩
    · rintro (⟨i, hit⟩ | ⟨key, even⟩)
      · obtain ⟨bound, get, active, sign⟩ := lookup_live inv.flags hit
        have ne := Nat.ne_of_lt bound
        refine ⟨i, (lookup_exact next code i).mpr ?_⟩
        rw [ids, flags, Array.size_push]
        exact ⟨by omega, by simpa [Array.getElem?_push, ne] using get,
          by simpa [Array.getElem?_push, inv.flags, ne] using active, sign⟩
      · refine ⟨s.ids.size, (lookup_exact next code s.ids.size).mpr ?_⟩
        rw [ids, flags, Array.size_push, Array.getElem?_push_size]
        exact ⟨by omega, congrArg some key, by rw [← inv.flags, Array.getElem?_push_size], even⟩

-- Deletions cannot be undone by adding a clause. The freshly assigned ID
-- is strictly above the high-water mark, even after a nonempty deletion.
private theorem blocked_next {s t : State} {n r code} (inv : History s)
    (ok : replay n s [r] = some t) (dead : Blocked s code) : Blocked t code := by
  have limits : magnitude code ≤ t.previous.toNat ∧ ¬Introduced r code := by
    cases r with
    | erase codes =>
      rw [(erase_shape ok).2.1]
      exact ⟨dead.old, id⟩
    | add id lits hs =>
      obtain ⟨fresh, _, _, prev, _⟩ := add_shape ok
      have strict := Nat.lt_of_le_of_lt dead.old (UInt64.lt_iff_toNat_lt.mp fresh)
      rw [prev, intro_iff]
      refine ⟨Nat.le_of_lt strict, ?_⟩
      rintro ⟨rfl, _⟩
      exact Nat.not_le_of_lt strict (Nat.mod_le _ _)
  refine ⟨limits.1, ?_⟩
  cases found : lookup t.ids t.active code with
  | none => rfl
  | some i =>
    obtain ⟨j, earlier⟩ := ((live_step inv ok code).mp ⟨i, found⟩).1.resolve_right limits.2
    rw [dead.absent] at earlier
    contradiction

private theorem blocked_forever {s t : State} {n cmds code} (inv : History s)
    (ok : replay n s cmds = some t) (dead : Blocked s code) :
    Blocked t code ∧ ∀ r ∈ cmds, code ∉ r.references := by
  induction cmds generalizing s with
  | nil =>
    obtain rfl := Option.some.inj ok
    exact ⟨dead, by simp⟩
  | cons r rs ih =>
    obtain ⟨mid, first, hist, rest⟩ := history_at_prefix inv [r] rs ok
    obtain ⟨still, tail⟩ := ih hist rest (blocked_next inv first dead)
    refine ⟨still, List.forall_mem_cons.mpr ⟨?_, tail⟩⟩
    intro mem
    obtain ⟨i, live⟩ := reference_live inv first code mem
    rw [dead.absent] at live
    contradiction

private theorem live_trace {n s t rs} (inv : History s) (ok : replay n s rs = some t)
    (code : UInt64) :
    Live t code ↔
      (Live s code ∨ ∃ r ∈ rs, Introduced r code) ∧
      ∀ r ∈ rs, code ∉ r.deletions := by
  induction rs generalizing s with
  | nil =>
    obtain rfl := Option.some.inj ok
    simp
  | cons r rs ih =>
    obtain ⟨mid, first, hist, rest⟩ := history_at_prefix inv [r] rs ok
    by_cases gone : code ∈ r.deletions
    · have absent := (blocked_forever hist rest (freshly_blocked inv first gone)).1.absent
      simp [Live, absent, gone]
    · rw [ih hist rest, live_step inv first]
      simp [gone, or_assoc]

private theorem initial_live (ls os : Array UInt64) (fits : os.size - 1 < UInt64.size)
    (code : UInt64) :
    Live (init ls os) code ↔
      code.toNat % signRadix = 0 ∧ 0 < magnitude code ∧ magnitude code ≤ os.size - 1 := by
  have inv := initial_history ls os fits
  constructor
  · rintro ⟨i, live⟩
    obtain ⟨inside, key, _, sign⟩ := lookup_live inv.flags live
    have exactMag : (magnitude code).toUInt64.toNat = magnitude code :=
      Nat.mod_eq_of_lt (Nat.lt_of_le_of_lt (Nat.div_le_self ..) code.toNat_lt)
    have limits := inv.bounds i inside
    rw [idAt, key, Option.getD_some] at limits
    have prev : (init ls os).previous.toNat = os.size - 1 := Nat.mod_eq_of_lt fits
    rw [prev] at limits
    exact ⟨sign, exactMag ▸ limits⟩
  · rintro ⟨sign, pos, bound⟩
    let i := magnitude code - 1
    have slot : i < os.size - 1 := by unfold i; omega
    have idx : i < (init ls os).ids.size := by simpa [init] using slot
    have val : i.toUInt64.toNat = i := Nat.mod_eq_of_lt (by omega : i < UInt64.size)
    have room : i.toUInt64.toNat + 1 < UInt64.size := by omega
    have exactID := SourceBounds.input_clause_id_exact i.toUInt64 room
    have next : Vesper.input_clause_id i.toUInt64 = (magnitude code).toUInt64 := by
      apply UInt64.toNat_inj.mp
      have small : (magnitude code).toUInt64.toNat = magnitude code :=
        Nat.mod_eq_of_lt (by omega : magnitude code < UInt64.size)
      rw [exactID, val, small]
      unfold i
      omega
    refine ⟨i, (lookup_exact inv code i).mpr ⟨idx, ?_, ?_, sign⟩⟩
    · rw [Array.getElem?_eq_getElem idx]
      simp only [init, List.getElem_toArray, List.getElem_map, List.getElem_range, next]
      rfl
    · simp [init, slot]

/-- An external criterion for a hint after a given prefix. Original IDs start
at one. A new ID may be sparse. Either must have the nonnegative wire sign
and must have escaped deletion throughout the prefix. -/
def Available (originals : Nat) (prefixRecords : List Record) (code : UInt64) : Prop :=
  ((∃ id : Nat, 0 < id ∧ id ≤ originals ∧ code.toNat = id + id) ∨
    ∃ r ∈ prefixRecords, Introduced r code) ∧
  ∀ r ∈ prefixRecords, code ∉ r.deletions

/-- The binary search and mutable flags recognize exactly the IDs specified
by the external record history. The length assumption is for the original
offset table, whose length is a machine word in Vesper. -/
theorem replay_available {ls os : Array UInt64} {records t}
    (fits : os.size - 1 < UInt64.size)
    (ok : replay (os.size - 1) (init ls os) records = some t) (code : UInt64) :
    (∃ i, lookup t.ids t.active code = some i) ↔ Available (os.size - 1) records code := by
  have original : Live (init ls os) code ↔
      ∃ id : Nat, 0 < id ∧ id ≤ os.size - 1 ∧ code.toNat = id + id := by
    rw [initial_live ls os fits]
    unfold magnitude signRadix
    constructor
    · rintro ⟨even, pos, bound⟩
      exact ⟨_, pos, bound, by omega⟩
    · rintro ⟨id, pos, bound, eqn⟩
      omega
  exact (live_trace (initial_history ls os fits) ok code).trans (by rw [original]; rfl)

/-- At every record boundary the references resolve to earlier, live
clauses. Each deletion is unique in its record and permanently excludes
that code from all later hints and deletions. -/
def ScopedReferences (originals : Nat) (stream : List Record) : Prop :=
  ∀ before r after, stream = before ++ r :: after →
    (∀ code ∈ r.references, Available originals before code) ∧
    r.deletions.Nodup ∧
    ∀ code ∈ r.deletions, ∀ later ∈ after, code ∉ later.references

theorem replay_scoped {ls os : Array UInt64} {stream t}
    (fits : os.size - 1 < UInt64.size)
    (ok : replay (os.size - 1) (init ls os) stream = some t) :
    ScopedReferences (os.size - 1) stream := by
  rintro before r after rfl
  obtain ⟨s, first, inv, tail⟩ := history_at_prefix (initial_history ls os fits) before (r :: after) ok
  obtain ⟨mid, one, hist, rest⟩ := history_at_prefix inv [r] after tail
  refine ⟨?_, ?_, ?_⟩
  · intro code mem
    exact (replay_available fits first code).mp (reference_live inv one code mem)
  · cases r with
    | add => exact List.Pairwise.nil
    | erase codes =>
      exact ((erase_accepts inv codes).mp ⟨_, (erase_shape one).2.2⟩).1
  · intro code mem
    exact (blocked_forever hist rest (freshly_blocked inv one mem)).2

-- An accepted byte stream cannot have an alternative interpretation with
-- stale references. Prove uniqueness on the grammar, irrespective of replay.
private theorem Field.exact_prefix {bs cs xs ys v w}
    (left : Field bs v) (right : Field cs w) (eqn : bs ++ xs = cs ++ ys) :
    v = w ∧ xs = ys := by
  let fuel := bs.length + cs.length
  have a := (SourceBounds.varint_exact fuel (bs ++ xs) xs v).mpr
    ⟨bs, rfl, Nat.le_add_right .., left.2⟩
  have b := (SourceBounds.varint_exact fuel (bs ++ xs) ys w).mpr
    ⟨cs, eqn, Nat.le_add_left .., right.2⟩
  exact Prod.mk.inj (Option.some.inj (a.symm.trans b))

private theorem Sequence.exact_prefix {bs cs xs ys vs ws}
    (left : Sequence bs vs) (right : Sequence cs ws) (eqn : bs ++ xs = cs ++ ys) :
    vs = ws ∧ xs = ys := by
  induction left generalizing cs ws with
  | last f =>
    cases right with
    | last g => exact ⟨rfl, (f.exact_prefix g eqn).2⟩
    | more nz g _ =>
      rw [List.append_assoc] at eqn
      exact False.elim (nz (f.exact_prefix g eqn).1.symm)
  | more nz f _ ih =>
    rw [List.append_assoc] at eqn
    cases right with
    | last g => exact False.elim (nz (f.exact_prefix g eqn).1)
    | more _ g rest =>
      rw [List.append_assoc] at eqn
      obtain ⟨rfl, restEq⟩ := f.exact_prefix g eqn
      obtain ⟨rfl, same⟩ := ih rest restEq
      exact ⟨rfl, same⟩

private theorem WireRecord.exact_prefix {bs cs xs ys r s}
    (left : WireRecord bs r) (right : WireRecord cs s) (eqn : bs ++ xs = cs ++ ys) :
    r = s ∧ xs = ys := by
  have tags : 'a'.toUInt8 ≠ 'd'.toUInt8 := by decide
  cases left with
  | add f _ lits hints =>
    cases right with
    | erase => exact False.elim (tags (List.cons.inj eqn).1)
    | add g _ more rest =>
      simp only [List.cons_append, List.cons.injEq, List.append_assoc] at eqn
      obtain ⟨rfl, litEq⟩ := f.exact_prefix g eqn.2
      obtain ⟨rfl, hintEq⟩ := lits.exact_prefix more litEq
      obtain ⟨rfl, same⟩ := hints.exact_prefix rest hintEq
      exact ⟨rfl, same⟩
  | erase ids =>
    cases right with
    | add => exact False.elim (tags (List.cons.inj eqn).1.symm)
    | erase ids' =>
      obtain ⟨rfl, same⟩ := ids.exact_prefix ids' (List.cons.inj eqn).2
      exact ⟨rfl, same⟩

private theorem WireStream.eq_of_eq {bs cs l r}
    (left : WireStream bs l) (right : WireStream cs r) (same : bs = cs) : l = r := by
  induction left generalizing cs r with
  | done =>
    cases right with
    | done => rfl
    | cons head => cases head <;> contradiction
  | cons first _ ih =>
    cases right with
    | done => cases first <;> contradiction
    | cons second tail =>
      obtain ⟨rfl, rest⟩ := first.exact_prefix second same
      rw [ih tail rest]

theorem WireStream.unique {bs l r} (left : WireStream bs l) (right : WireStream bs r) : l = r :=
  left.eq_of_eq right rfl

theorem check_scoped {ls os bytes} (fits : os.size - 1 < UInt64.size)
    (accepted : check ls os bytes = true) :
    ∃ stream, WireStream bytes.data.toList stream ∧ ScopedReferences (os.size - 1) stream := by
  obtain ⟨stream, _, wire, run, _⟩ := check_trace accepted
  exact ⟨stream, wire, replay_scoped fits run⟩

/-- A complete candidate parse and one out-of-scope reference suffice to
reject the bytes. This includes forward, stale, sparse-gap and odd hints.
No earlier step of the candidate stream needs to succeed. -/
theorem reject_unavailable {ls os : Array UInt64} {bytes : ByteArray} {before r after code}
    (fits : os.size - 1 < UInt64.size)
    (wire : WireStream bytes.data.toList (before ++ r :: after))
    (refers : code ∈ r.references) (missing : ¬ Available (os.size - 1) before code) :
    check ls os bytes = false := by
  apply Bool.eq_false_iff.mpr
  intro accepted
  obtain ⟨stream, parsed, scope⟩ := check_scoped fits accepted
  exact missing ((scope before r after (parsed.unique wire)).1 code refers)

/-- Deleting a code and later using it is always rejected, regardless of
intervening additions or the caller's formula. -/
theorem reject_deleted {ls os : Array UInt64} {bytes : ByteArray}
    {before deletions between r after code} (fits : os.size - 1 < UInt64.size)
    (wire : WireStream bytes.data.toList
      (before ++ .erase deletions :: (between ++ r :: after)))
    (deleted : code ∈ deletions) (refers : code ∈ r.references) :
    check ls os bytes = false := by
  apply Bool.eq_false_iff.mpr
  intro accepted
  obtain ⟨stream, parsed, scope⟩ := check_scoped fits accepted
  have removed := (scope _ _ _ (parsed.unique wire)).2.2 code deleted
  exact removed r (List.mem_append_right between List.mem_cons_self) refers

-- Derive y at sparse ID 10, delete 10, derive y again at 20, and
-- conclude at 30. Identical clauses do not make their IDs interchangeable.
private def sparseReuse (hint : UInt8) : ByteArray :=
  ⟨#[97,20,4,0,2,4,0,100,20,0,97,40,4,0,2,4,0,97,60,0,hint,6,0]⟩

theorem sparse_reuse_control :
    check #[2,4,3,5] #[0,2,3,4] (sparseReuse 40) = true ∧
    check #[2,4,3,5] #[0,2,3,4] (sparseReuse 20) = false ∧
    check #[2,4,3,5] #[0,2,3,4] (sparseReuse 30) = false ∧
    check #[2,4,3,5] #[0,2,3,4] (sparseReuse 60) = false := by decide +kernel

/-- info: 'Vesper.Kernel.NativeRUP.WireStream.unique' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms WireStream.unique

/-- info: 'Vesper.Kernel.NativeRUP.replay_available' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms replay_available

/-- info: 'Vesper.Kernel.NativeRUP.check_scoped' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms check_scoped

/-- info: 'Vesper.Kernel.NativeRUP.reject_unavailable' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms reject_unavailable

/-- info: 'Vesper.Kernel.NativeRUP.reject_deleted' depends on axioms: [propext, Classical.choice, Quot.sound] -/
#guard_msgs in
#print axioms reject_deleted

end Vesper.Kernel.NativeRUP
