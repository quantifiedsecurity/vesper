import DecisionExtracted
import ContinuationFissionWorkers
import LoanCoverage
import GrammarNonMalleability
import ArenaLoweringModel
import RuntimeFrames

/-!
# Chapter 1 models against the compiler and runtime

`DecisionExtracted` is generated from the source that the compiler and the
runtime run: `fission_views.ves`, `modal_transfer.ves`, `ints.ves::fits_width`,
`walker.ves::missing_caps`, `ssa.ves::phi_join`, `fibers.ves::stack_plan`,
the handle check and release of `wheel.ves`, the parser's suffixed literal
range rule in `util.ves` and the frame offsets of `bare.ves`. Each theorem here states a
property of those definitions, and where a model in `lean/` covers the same
rule, relates the two.

The theorems speak about these functions. They do not cover the code that
builds their arguments, such as how the checker finds a capture's place or how
the walker reads an effect row.
-/

namespace Vesper.DecisionCorrespondence

/-! ## Captures and loan ranges (`fission_views.ves`) -/

theorem ranges_overlap_iff (lo hi start stop : UInt64) :
    «Vesper».«ranges_overlap» lo hi start stop = true ↔ lo < stop ∧ start < hi := by
  simp [«Vesper».«ranges_overlap»]
  by_cases h : lo < stop <;> simp [h, Id.run, pure]

/-- Ranges the checker reports as apart are separate byte loans. -/
theorem separate_of_no_overlap {lo hi start stop : UInt64}
    (h : «Vesper».«ranges_overlap» lo hi start stop = false) (w₁ w₂ : Bool) :
    Vesper.ScopedMemory.Separate ⟨lo.toNat, hi.toNat, w₁⟩ ⟨start.toNat, stop.toNat, w₂⟩ := by
  have apart : ¬(lo < stop ∧ start < hi) := by
    intro both
    rw [(ranges_overlap_iff lo hi start stop).mpr both] at h
    cases h
  simp only [Vesper.ScopedMemory.Separate]
  simp only [UInt64.lt_iff_toNat_lt] at apart
  omega

/-- A byte in both ranges is found, whichever endpoints of the second range
are unknown to the checker. -/
theorem possible_overlap_finds_shared_byte (lo hi start stop byte : UInt64)
    (first last : Option UInt64)
    (hFirst : ∀ v, first = some v → v = start) (hLast : ∀ v, last = some v → v = stop)
    (inFirst : lo ≤ byte ∧ byte < hi) (inSecond : start ≤ byte ∧ byte < stop) :
    «Vesper».«possible_overlap» lo hi first last = true := by
  have loByte := UInt64.le_iff_toNat_le.mp inFirst.1
  have byteHi := UInt64.lt_iff_toNat_lt.mp inFirst.2
  have startByte := UInt64.le_iff_toNat_le.mp inSecond.1
  have byteStop := UInt64.lt_iff_toNat_lt.mp inSecond.2
  have from' : (first.getD lo).toNat ≤ byte.toNat := by
    cases first with
    | none => simpa using loByte
    | some v => simpa [hFirst v rfl] using startByte
  have to' : byte.toNat < (last.getD hi).toNat := by
    cases last with
    | none => simpa using byteHi
    | some v => simpa [hLast v rfl] using byteStop
  have nonempty : first.getD lo < last.getD hi := by
    rw [UInt64.lt_iff_toNat_lt]; omega
  have overlap : «Vesper».«ranges_overlap» lo hi (first.getD lo) (last.getD hi) = true := by
    rw [ranges_overlap_iff, UInt64.lt_iff_toNat_lt, UInt64.lt_iff_toNat_lt]; omega
  cases first <;> cases last <;>
    simp_all [«Vesper».«possible_overlap», «Vesper».«Option::unwrap_or», Id.run, pure]

/-- The same with any endpoint of either range unknown. -/
theorem reap_ranges_finds_shared_byte (lo hi start stop byte : UInt64)
    (lower upper first last : Option UInt64)
    (hLower : ∀ v, lower = some v → v = lo) (hUpper : ∀ v, upper = some v → v = hi)
    (hFirst : ∀ v, first = some v → v = start) (hLast : ∀ v, last = some v → v = stop)
    (inFirst : lo ≤ byte ∧ byte < hi) (inSecond : start ≤ byte ∧ byte < stop) :
    «Vesper».«reap_ranges» lower upper first last = true := by
  have loByte := UInt64.le_iff_toNat_le.mp inFirst.1
  have byteHi := UInt64.lt_iff_toNat_lt.mp inFirst.2
  have hiMax := hi.toNat_lt
  have from' : lower.getD 0 ≤ byte := by
    rw [UInt64.le_iff_toNat_le]
    cases lower with
    | none => simp
    | some v => simpa [hLower v rfl] using loByte
  have to' : byte < upper.getD 18446744073709551615 := by
    rw [UInt64.lt_iff_toNat_lt]
    cases upper with
    | none => simp; omega
    | some v => simpa [hUpper v rfl] using byteHi
  have found := possible_overlap_finds_shared_byte (lower.getD 0)
    (upper.getD 18446744073709551615) start stop byte first last hFirst hLast
    ⟨from', to'⟩ inSecond
  have nonempty : lower.getD 0 < upper.getD 18446744073709551615 := by
    rw [UInt64.lt_iff_toNat_lt]
    have := UInt64.le_iff_toNat_le.mp from'
    have := UInt64.lt_iff_toNat_lt.mp to'
    omega
  cases lower <;> cases upper <;>
    simp_all [«Vesper».«reap_ranges», «Vesper».«Option::unwrap_or», Id.run, pure]

/-- A parent offset is added only when the sum does not wrap. -/
theorem parent_bound_exact (base offset : Option UInt64) (bound : UInt64)
    (h : «Vesper».«parent_bound» base offset = some bound) :
    ∃ b o, base = some b ∧ offset = some o ∧ bound.toNat = b.toNat + o.toNat := by
  cases base with
  | none => simp [«Vesper».«parent_bound», Id.run, pure] at h
  | some b =>
    cases offset with
    | none => simp [«Vesper».«parent_bound», Id.run, pure] at h
    | some o =>
      refine ⟨b, o, rfl, rfl, ?_⟩
      simp [«Vesper».«parent_bound»] at h
      split at h
      · simp [Id.run, pure] at h
      · rename_i noWrap
        simp [Id.run, pure] at h
        subst h
        have hb := b.toNat_lt
        have ho := o.toNat_lt
        rw [UInt64.lt_iff_toNat_lt, UInt64.toNat_add] at noWrap
        rw [UInt64.toNat_add]
        omega

open Vesper.ContinuationFissionWorkers in
/-- The model's capture site for a reaper capture of the bytes `[lo, hi)`. -/
def captureSite (x : «Vesper».«ReapCapture») (lo hi : UInt64) : CaptureSite :=
  ⟨x.«owner».toNat, lo.toNat, hi.toNat - lo.toNat, x.«exclusive»⟩

/-- Two captures that the checker does not report are compatible in the
suspension model. -/
theorem unreported_captures_compatible (x y : «Vesper».«ReapCapture») (missing : UInt32)
    (xlo xhi ylo yhi : UInt64) (hx : xlo ≤ xhi) (hy : ylo ≤ yhi)
    (h : «Vesper».«reap_conflict» x y missing
      («Vesper».«ranges_overlap» xlo xhi ylo yhi) = false) :
    Vesper.ContinuationFissionWorkers.capturesCompatible
      (captureSite x xlo xhi) (captureSite y ylo yhi) = true := by
  simp only [Vesper.ContinuationFissionWorkers.capturesCompatible, captureSite,
    Bool.or_eq_true, Bool.not_eq_true', Bool.or_eq_false_iff]
  by_cases exclusive : x.«exclusive» = true ∨ y.«exclusive» = true
  · by_cases owners : x.«owner» = y.«owner»
    · have either : (x.«exclusive» || y.«exclusive») = true := by
        rcases exclusive with e | e <;> simp [e]
      have noOverlap : «Vesper».«ranges_overlap» xlo xhi ylo yhi = false := by
        cases hOverlap : «Vesper».«ranges_overlap» xlo xhi ylo yhi with
        | false => rfl
        | true =>
          rw [hOverlap] at h
          simp [«Vesper».«reap_conflict», Id.run, pure, owners] at h
          rcases exclusive with e | e <;> cases hx' : x.«exclusive» <;>
            cases hy' : y.«exclusive» <;> simp_all
      have apart : ¬(xlo < yhi ∧ ylo < xhi) := by
        intro both
        rw [(ranges_overlap_iff xlo xhi ylo yhi).mpr both] at noOverlap
        cases noOverlap
      simp only [UInt64.lt_iff_toNat_lt] at apart
      have hx' := UInt64.le_iff_toNat_le.mp hx
      have hy' := UInt64.le_iff_toNat_le.mp hy
      rcases (show xhi.toNat ≤ ylo.toNat ∨ yhi.toNat ≤ xlo.toNat by omega) with before | after
      · exact Or.inl (Or.inr (decide_eq_true (show
          xlo.toNat + (xhi.toNat - xlo.toNat) ≤ ylo.toNat by omega)))
      · exact Or.inr (decide_eq_true (show
          ylo.toNat + (yhi.toNat - ylo.toNat) ≤ xlo.toNat by omega))
    · refine Or.inl (Or.inl (Or.inr ?_))
      exact decide_eq_true (show x.«owner».toNat ≠ y.«owner».toNat from
        fun same => owners (UInt32.toNat_inj.mp same))
  · exact Or.inl (Or.inl (Or.inl (by
      simp only [not_or, Bool.not_eq_true] at exclusive
      exact ⟨exclusive.1, exclusive.2⟩)))

/-! ## Modal joins and crossings (`modal_transfer.ves`) -/

/-- The joined word is the two inputs, plus the failed-annotation marker when
the child does not satisfy its own annotation. -/
private theorem join_argument_word (previous child required : UInt64) (m : «Vesper».«ModalBits») :
    ∃ marker, «Vesper».«join_argument» previous child required m = previous ||| marker ||| child := by
  by_cases h : «Vesper».«crossing_conflict» child required m = true
  · exact ⟨4096, by simp [«Vesper».«join_argument», h, Id.run, pure]⟩
  · exact ⟨0, by simp [«Vesper».«join_argument», h, Id.run, pure]⟩

/-- Every bit of `part` is set in `whole`. -/
def Within (part whole : UInt64) : Prop := part &&& whole = part

private theorem within_trans {a b c : UInt64} (first : Within a b) (second : Within b c) :
    Within a c := by
  unfold Within at *
  rw [← first, UInt64.and_assoc, second]

/-- Joining a child's facts keeps every fact of the parent and of the child. -/
theorem join_argument_keeps (previous child required : UInt64) (m : «Vesper».«ModalBits») :
    Within previous («Vesper».«join_argument» previous child required m) ∧
    Within child («Vesper».«join_argument» previous child required m) := by
  obtain ⟨marker, word⟩ := join_argument_word previous child required m
  rw [word]
  constructor <;>
  · unfold Within
    apply UInt64.eq_of_toBitVec_eq
    apply BitVec.eq_of_getElem_eq
    intro i hi
    simp only [UInt64.toBitVec_and, UInt64.toBitVec_or, BitVec.getElem_and, BitVec.getElem_or]
    cases previous.toBitVec[i] <;> cases marker.toBitVec[i] <;> cases child.toBitVec[i] <;> rfl

/-- The walk over a declaration's arguments, as `field_facts` folds it. -/
def joinArguments (m : «Vesper».«ModalBits») (seed : UInt64)
    (args : List (UInt64 × UInt64)) : UInt64 :=
  args.foldl (fun bits arg => «Vesper».«join_argument» bits arg.1 arg.2 m) seed

/-- The facts of a declaration contain its own and those of every argument. -/
theorem joinArguments_covers (m : «Vesper».«ModalBits») (seed : UInt64)
    (args : List (UInt64 × UInt64)) :
    Within seed (joinArguments m seed args) ∧
    ∀ arg ∈ args, Within arg.1 (joinArguments m seed args) := by
  induction args generalizing seed with
  | nil => exact ⟨UInt64.and_self, fun _ impossible => by cases impossible⟩
  | cons first rest ih =>
    have step := join_argument_keeps seed first.1 first.2 m
    have tail := ih («Vesper».«join_argument» seed first.1 first.2 m)
    refine ⟨within_trans step.1 tail.1, fun arg member => ?_⟩
    rcases List.mem_cons.mp member with rfl | later
    · exact within_trans step.2 tail.1
    · exact tail.2 arg later

private theorem crossing_conflict_iff (actual required : UInt64) (m : «Vesper».«ModalBits») :
    «Vesper».«crossing_conflict» actual required m = true ↔
      (required &&& m.«usage» ≠ 0 ∧
        (required &&& m.«usage») &&& ((required &&& m.«usage») - 1) ≠ 0) ∨
      (required &&& m.«portable» ≠ 0 ∧ (actual ||| required) &&& m.«pinned» ≠ 0) ∨
      (required &&& m.«uncontended» ≠ 0 ∧ (actual ||| required) &&& m.«contended» ≠ 0) ∨
      (required &&& m.«unordered» ≠ 0 ∧ (actual ||| required) &&& m.«lifo» ≠ 0) := by
  simp [«Vesper».«crossing_conflict»]
  by_cases h1 : required &&& m.«usage» = 0 <;>
    by_cases h2 : (required &&& m.«usage») &&& ((required &&& m.«usage») - 1) = 0 <;>
    by_cases h3 : required &&& m.«portable» = 0 <;>
    by_cases h4 : (actual ||| required) &&& m.«pinned» = 0 <;>
    by_cases h5 : required &&& m.«uncontended» = 0 <;>
    by_cases h6 : (actual ||| required) &&& m.«contended» = 0 <;>
    by_cases h7 : required &&& m.«unordered» = 0 <;>
    simp [h1, h2, h3, h4, h5, h6, h7, Id.run, pure]

private theorem crossing_conflict_more (actual more required : UInt64) (m : «Vesper».«ModalBits»)
    (h : «Vesper».«crossing_conflict» actual required m = true) :
    «Vesper».«crossing_conflict» (actual ||| more) required m = true := by
  have grows : ∀ mask : UInt64, (actual ||| required) &&& mask ≠ 0 →
      (actual ||| more ||| required) &&& mask ≠ 0 := by
    intro mask nonzero zero
    apply nonzero
    have split : (actual ||| more ||| required) &&& mask =
        ((actual ||| required) &&& mask) ||| (more &&& mask) := by
      apply UInt64.eq_of_toBitVec_eq
      simp only [UInt64.toBitVec_and, UInt64.toBitVec_or, BitVec.and_or_distrib_right]
      ac_rfl
    rw [split] at zero
    exact (UInt64.or_eq_zero_iff.mp zero).1
  rw [crossing_conflict_iff] at h ⊢
  rcases h with usage | ⟨want, pinned⟩ | ⟨want, contended⟩ | ⟨want, lifo⟩
  · exact Or.inl usage
  · exact Or.inr (Or.inl ⟨want, grows _ pinned⟩)
  · exact Or.inr (Or.inr (Or.inl ⟨want, grows _ contended⟩))
  · exact Or.inr (Or.inr (Or.inr ⟨want, grows _ lifo⟩))

/-- A requirement that a part of a value conflicts with also conflicts with
the joined value, so an admitted crossing admits every part. -/
theorem admitted_join_admits_parts (previous child annotation required : UInt64)
    (m : «Vesper».«ModalBits»)
    (h : «Vesper».«crossing_conflict»
      («Vesper».«join_argument» previous child annotation m) required m = false) :
    «Vesper».«crossing_conflict» previous required m = false ∧
    «Vesper».«crossing_conflict» child required m = false := by
  obtain ⟨marker, word⟩ := join_argument_word previous child annotation m
  rw [word] at h
  constructor
  · apply Bool.eq_false_iff.mpr
    intro conflicting
    have := crossing_conflict_more _ child _ _ (crossing_conflict_more _ marker _ _ conflicting)
    rw [this] at h
    cases h
  · apply Bool.eq_false_iff.mpr
    intro conflicting
    have grown := crossing_conflict_more _ (previous ||| marker) _ _ conflicting
    have order : child ||| (previous ||| marker) = previous ||| marker ||| child := by
      apply UInt64.eq_of_toBitVec_eq
      simp only [UInt64.toBitVec_or]
      ac_rfl
    rw [order, h] at grown
    cases grown

/-! ## Integer literal ranges (`ints.ves`) -/

open Vesper.GrammarNonMalleability.Classification (IntWidth inRange)

def litValue (v : «Vesper».«Lit») : Int :=
  let magnitude : Int := (v.«hi».toNat * 2 ^ 64 + v.«mag».toNat : Nat)
  if v.«neg» then -magnitude else magnitude

private theorem shifted_one :
    «Vesper».«wrapping_shl_u64» 1 7 = 128 ∧ «Vesper».«wrapping_shl_u64» 1 8 = 256 ∧
    «Vesper».«wrapping_shl_u64» 1 15 = 32768 ∧ «Vesper».«wrapping_shl_u64» 1 16 = 65536 ∧
    «Vesper».«wrapping_shl_u64» 1 31 = 2147483648 ∧ «Vesper».«wrapping_shl_u64» 1 32 = 4294967296 ∧
    «Vesper».«wrapping_shl_u64» 1 63 = 9223372036854775808 := by decide

/-- The type checker accepts a literal for a width exactly when the value is
in that width's range. A negative literal is never zero. -/
theorem fits_width_iff_in_range (w : IntWidth) (v : «Vesper».«Lit»)
    (nonzero : v.«neg» = true → v.«hi» ≠ 0 ∨ v.«mag» ≠ 0) :
    «Vesper».«fits_width» (UInt32.ofNat w.bits) (!w.isSigned) v = true ↔
      inRange w (litValue v) := by
  obtain ⟨s7, s8, s15, s16, s31, s32, s63⟩ := shifted_one
  obtain ⟨neg, mag, hi⟩ := v
  have magBound := mag.toNat_lt
  have hiBound := hi.toNat_lt
  have hiZero : hi = 0 ↔ hi.toNat = 0 := by rw [← UInt64.toNat_inj]; rfl
  have magZero : mag = 0 ↔ mag.toNat = 0 := by rw [← UInt64.toNat_inj]; rfl
  cases w <;> cases neg <;>
    simp [«Vesper».«fits_width», IntWidth.bits, IntWidth.isSigned, inRange, litValue, Id.run, pure,
      s7, s8, s15, s16, s31, s32, s63] at nonzero ⊢ <;>
    by_cases zero : hi = 0 <;> (try have := mt hiZero.mpr zero) <;>
    (try simp [zero, UInt64.lt_iff_toNat_lt, UInt64.le_iff_toNat_le, ← UInt64.toNat_inj] at nonzero ⊢)
  all_goals (repeat' split)
  all_goals (try simp [← UInt64.toNat_inj])
  all_goals (intros; omega)

/-! ## Capabilities down the call chain (`walker.ves`) -/

/-- The bits a capability mask may use. -/
def capabilityMask : UInt8 := 15

private theorem missing_caps_word (body carried : UInt8) :
    «Vesper».«missing_caps» body carried = body &&& (carried ^^^ capabilityMask) := by
  simp [«Vesper».«missing_caps», capabilityMask, Id.run, pure]

theorem missing_caps_zero_iff (body carried : UInt8) (h : body &&& capabilityMask = body) :
    «Vesper».«missing_caps» body carried = 0 ↔ body &&& carried = body := by
  rw [missing_caps_word, ← UInt8.toBitVec_inj, ← UInt8.toBitVec_inj]
  have covered := UInt8.toBitVec_inj.mpr h
  simp only [UInt8.toBitVec_and, UInt8.toBitVec_xor, UInt8.toBitVec_zero] at covered ⊢
  have bit : ∀ (i : Nat) (hi : i < 8),
      body.toBitVec[i] = true → capabilityMask.toBitVec[i] = true := by
    intro i hi set
    have := congrArg (fun x : BitVec 8 => x[i]) covered
    simp only [BitVec.getElem_and, set, Bool.true_and] at this
    exact this
  constructor <;> intro none <;> apply BitVec.eq_of_getElem_eq <;> intro i hi <;>
    have here := congrArg (fun x : BitVec 8 => x[i]) none <;>
    have inMask := bit i hi <;>
    simp only [BitVec.getElem_and, BitVec.getElem_xor, BitVec.getElem_zero] at here ⊢ <;>
    cases hb : body.toBitVec[i] <;> cases hc : carried.toBitVec[i] <;>
    cases hm : capabilityMask.toBitVec[i] <;> simp_all

/-- Each call in the chain passes the checker's test. -/
def AcceptedChain : UInt8 → List UInt8 → Prop
  | _, [] => True
  | caller, callee :: rest =>
      «Vesper».«missing_caps» caller callee = 0 ∧ AcceptedChain callee rest

/-- Accepted calls keep every capability of the first function, however long
the chain is. -/
theorem accepted_chain_keeps_capabilities (root : UInt8) (chain : List UInt8)
    (hRoot : root &&& capabilityMask = root)
    (accepted : AcceptedChain root chain) :
    ∀ callee ∈ chain, root &&& callee = root := by
  have step : ∀ callee next : UInt8, root &&& callee = root →
      «Vesper».«missing_caps» callee next = 0 → root &&& next = root := by
    intro callee next kept accepts
    apply (missing_caps_zero_iff root next hRoot).mp
    rw [missing_caps_word] at accepts ⊢
    rw [← kept, UInt8.and_assoc, accepts]
    exact UInt8.and_zero
  have walk : ∀ (chain : List UInt8) (caller : UInt8), root &&& caller = root →
      AcceptedChain caller chain → ∀ callee ∈ chain, root &&& callee = root := by
    intro chain
    induction chain with
    | nil => intro _ _ _ _ impossible; cases impossible
    | cons next rest ih =>
      intro caller kept accepts callee member
      have here := step caller next kept accepts.1
      rcases List.mem_cons.mp member with rfl | later
      · exact here
      · exact ih next here accepts.2 callee later
  exact walk chain root UInt8.and_self accepted

/-! ## SSA block parameters (`ssa.ves`) -/

/-- The loop of `finish_predecessors_lookup`, over the resolved predecessor
values. -/
def joinPredecessors (sentinel : UInt32) (vals : List UInt32) : «Vesper».«Phi» :=
  vals.foldl (fun phi v => «Vesper».«phi_join» phi v sentinel) «Vesper».«no_phi»

private theorem phi_join_self (phi : «Vesper».«Phi») (v sentinel : UInt32) (h : v = sentinel) :
    «Vesper».«phi_join» phi v sentinel = phi := by
  simp [«Vesper».«phi_join», h, Id.run, pure]

private theorem phi_join_first (phi : «Vesper».«Phi») (v sentinel : UInt32) (h : v ≠ sentinel)
    (first : phi.«any» = false) :
    «Vesper».«phi_join» phi v sentinel = ⟨v, true, phi.«same»⟩ := by
  simp [«Vesper».«phi_join», h, first, Id.run, pure]

private theorem phi_join_later (phi : «Vesper».«Phi») (v sentinel : UInt32) (h : v ≠ sentinel)
    (later : phi.«any» = true) :
    «Vesper».«phi_join» phi v sentinel =
      ⟨phi.«value», true, phi.«same» && (v == phi.«value»)⟩ := by
  cases same : phi.«same» <;> simp [«Vesper».«phi_join», h, later, same, Id.run, pure]

/-- Once a value has been seen, the rest of the loop only compares with it. -/
private theorem phi_fold_seen (sentinel value : UInt32) (vals : List UInt32) (same : Bool) :
    vals.foldl (fun phi v => «Vesper».«phi_join» phi v sentinel) ⟨value, true, same⟩ =
      ⟨value, true, same && (vals.filter (· != sentinel)).all (· == value)⟩ := by
  induction vals generalizing same with
  | nil => simp
  | cons v rest ih =>
    by_cases own : v = sentinel
    · rw [List.foldl_cons, phi_join_self _ _ _ own, ih]
      simp [own]
    · rw [List.foldl_cons, phi_join_later _ _ _ own rfl, ih]
      simp [own, Bool.and_assoc]

private theorem join_predecessors_eq (sentinel : UInt32) (vals : List UInt32) :
    joinPredecessors sentinel vals =
      match vals.filter (· != sentinel) with
      | [] => «Vesper».«no_phi»
      | v :: rest => ⟨v, true, rest.all (· == v)⟩ := by
  unfold joinPredecessors
  induction vals with
  | nil => rfl
  | cons v rest ih =>
    by_cases own : v = sentinel
    · rw [List.foldl_cons, phi_join_self _ _ _ own, ih]
      simp [own]
    · have start : «Vesper».«no_phi».«any» = false := by rfl
      have clean : «Vesper».«no_phi».«same» = true := by rfl
      rw [List.foldl_cons, phi_join_first _ _ _ own start, phi_fold_seen, clean]
      simp [own]

/-- The compiler's loop decides a block parameter as the model's
`collapseCommon` does. With no other value the compiler emits a zero, which
the model writes as value 0. -/
theorem join_predecessors_collapses (sentinel : UInt32) (vals : List UInt32) :
    Vesper.ArenaLoweringModel.collapseCommon sentinel.toNat (vals.map (·.toNat)) =
      (let phi := joinPredecessors sentinel vals
       if phi.«any» = false then some 0
       else if phi.«same» then some phi.«value».toNat else none) := by
  have others : (vals.map (·.toNat)).filter (· != sentinel.toNat) =
      (vals.filter (· != sentinel)).map (·.toNat) := by
    rw [List.filter_map]
    congr 1
  rw [join_predecessors_eq]
  unfold Vesper.ArenaLoweringModel.collapseCommon
  dsimp only
  rw [others]
  cases vals.filter (· != sentinel) with
  | nil => rfl
  | cons first rest =>
    have agrees : (rest.map (·.toNat)).all (· == first.toNat) = rest.all (· == first) := by
      rw [List.all_map]
      congr 1
    simp [agrees]

/-! ## Fiber stacks (`fibers.ves`) -/

private theorem neg_two_pow_and (x : BitVec 64) (k : Nat) (hk : k < 64) :
    x &&& -(BitVec.twoPow 64 k) = (x >>> k) <<< k := by
  apply BitVec.eq_of_getElem_eq
  intro i hi
  have low : (∃ j, j < i ∧ (BitVec.twoPow 64 k).getLsbD j = true) ↔ k < i := by
    constructor
    · rintro ⟨j, below, set⟩
      simp [BitVec.getLsbD_twoPow] at set
      omega
    · intro below
      exact ⟨k, below, by simp [hk]⟩
  simp only [BitVec.getElem_and, BitVec.getElem_neg, BitVec.getElem_shiftLeft,
    BitVec.getElem_ushiftRight, low, BitVec.getElem_twoPow]
  by_cases below : i < k
  · have h1 : i ≠ k := by omega
    have h2 : ¬k < i := by omega
    simp [below, h1, h2]
  · have at' : k + (i - k) = i := by omega
    rw [at', BitVec.getLsbD_eq_getElem hi]
    by_cases same : i = k
    · simp [same]
    · have h2 : k < i := by omega
      simp [below, same, h2]

/-- Masking with the negation of a power of two rounds down to it. -/
private theorem round_down_toNat (x page : UInt64) (k : Nat) (hk : k < 64)
    (hPage : page.toNat = 2 ^ k) :
    (x &&& -page).toNat = x.toNat / 2 ^ k * 2 ^ k := by
  have shape : page.toBitVec = BitVec.twoPow 64 k := by
    apply BitVec.eq_of_toNat_eq
    rw [BitVec.toNat_twoPow_of_lt hk]
    exact hPage
  have bound := x.toNat_lt
  rw [← UInt64.toNat_toBitVec, UInt64.toBitVec_and, UInt64.toBitVec_neg, shape,
    neg_two_pow_and _ _ hk, BitVec.toNat_shiftLeft, BitVec.toNat_ushiftRight,
    Nat.shiftRight_eq_div_pow, Nat.shiftLeft_eq, UInt64.toNat_toBitVec]
  apply Nat.mod_eq_of_lt
  exact Nat.lt_of_le_of_lt (Nat.div_mul_le_self _ _) bound

private theorem two_pages_last (page len : UInt64) : page + page + len = len + page + page := by
  ac_rfl

/-- What an accepted plan records: the rounded request and two more pages. -/
private theorem stack_plan_ok (bytes page : UInt64) (s : «Vesper».«Stack»)
    (h : «Vesper».«stack_plan» bytes page = .ok s) :
    ∃ request : UInt64,
      request = (if bytes = 0 then 262144 else bytes) ∧
      request ≤ 281474976710656 ∧
      ¬((request + page - 1) &&& -page) < 4 * page ∧
      s.«len» = (request + page - 1) &&& -page ∧
      s.«map_len» = s.«len» + page + page := by
  by_cases small : page < 192
  · simp [«Vesper».«stack_plan», small, Id.run, pure] at h
  by_cases huge : 281474976710656 < page
  · simp [«Vesper».«stack_plan», small, huge, Id.run, pure] at h
  by_cases power : page &&& page - 1 = 0
  case neg =>
    simp [«Vesper».«stack_plan», small, huge, power, Id.run, pure] at h
  simp [«Vesper».«stack_plan», «Vesper».«guard_bytes», small, huge, power] at h
  by_cases default : bytes = 0
  · refine ⟨262144, by simp [default], by decide, ?_⟩
    simp only [default, ↓reduceIte] at h
    split at h
    · cases h
    · rename_i large
      cases h
      exact ⟨large, rfl, two_pages_last _ _⟩
  · refine ⟨bytes, by simp [default], ?_⟩
    simp only [default, ↓reduceIte] at h
    split at h
    · cases h
    · rename_i fits
      split at h
      · cases h
      · rename_i large
        cases h
        exact ⟨UInt64.not_lt.mp fits, large, rfl, two_pages_last _ _⟩

/-- The stack reservation for a page of `2 ^ k` bytes: a whole number of
pages, at least four, no smaller than the request, with two more pages below
it: the context page and the one-page guard that Linux and macOS use. -/
theorem stack_plan_layout (bytes page : UInt64) (k : Nat) (hk : 12 ≤ k) (hk' : k ≤ 32)
    (hPage : page.toNat = 2 ^ k) (s : «Vesper».«Stack»)
    (h : «Vesper».«stack_plan» bytes page = .ok s) :
    s.«len».toNat % page.toNat = 0 ∧
    4 * page.toNat ≤ s.«len».toNat ∧
    bytes.toNat ≤ s.«len».toNat ∧
    s.«map_len».toNat = s.«len».toNat + 2 * page.toNat := by
  obtain ⟨request, chosen, capped, enough, len, mapLen⟩ := stack_plan_ok bytes page s h
  have pageLow : 2 ^ 12 ≤ page.toNat := hPage ▸ Nat.pow_le_pow_right (by decide) hk
  have pageHigh : page.toNat ≤ 2 ^ 32 := hPage ▸ Nat.pow_le_pow_right (by decide) hk'
  have capped' : request.toNat ≤ 281474976710656 := UInt64.le_iff_toNat_le.mp capped
  have sum : (request + page - 1).toNat = request.toNat + page.toNat - 1 := by
    have one : (1 : UInt64).toNat = 1 := rfl
    have add : (request + page).toNat = request.toNat + page.toNat := by
      rw [UInt64.toNat_add]; omega
    rw [UInt64.toNat_sub_of_le _ _ (UInt64.le_iff_toNat_le.mpr (by omega)), add, one]
  have rounded : s.«len».toNat =
      (request.toNat + page.toNat - 1) / page.toNat * page.toNat := by
    rw [len, round_down_toNat _ _ k (by omega) hPage, sum, hPage]
  have below : s.«len».toNat ≤ request.toNat + page.toNat - 1 :=
    rounded ▸ Nat.div_mul_le_self _ _
  have covers : request.toNat ≤ s.«len».toNat := by
    have cut := Nat.div_add_mod (request.toNat + page.toNat - 1) page.toNat
    have rest := Nat.mod_lt (request.toNat + page.toNat - 1) (show 0 < page.toNat by omega)
    rw [Nat.mul_comm] at cut
    omega
  have four : 4 * page.toNat ≤ s.«len».toNat := by
    have scaled : (4 * page).toNat = 4 * page.toNat := by
      have : (4 : UInt64).toNat = 4 := rfl
      rw [UInt64.toNat_mul, this]; omega
    rw [← len, UInt64.lt_iff_toNat_lt, scaled] at enough
    omega
  have asked : bytes.toNat ≤ request.toNat := by
    rw [chosen]
    split
    · rename_i zero
      simp [zero]
    · exact Nat.le_refl _
  refine ⟨?_, four, Nat.le_trans asked covers, ?_⟩
  · rw [rounded]
    exact Nat.mul_mod_left _ _
  · rw [mapLen, UInt64.toNat_add, UInt64.toNat_add]
    omega

/-- That reservation, mapped at a page-aligned address that the scheduler
stack does not share, is an admissible driver frame. -/
theorem stack_plan_admits_frame (bytes page map : UInt64) (k : Nat) (hk : 12 ≤ k) (hk' : k ≤ 32)
    (hPage : page.toNat = 2 ^ k) (s : «Vesper».«Stack»)
    (h : «Vesper».«stack_plan» bytes page = .ok s)
    (hMap : map.toNat % page.toNat = 0) (schedLow schedHigh : Nat)
    (apart : map.toNat + s.«map_len».toNat ≤ schedLow ∨ schedHigh ≤ map.toNat) :
    Vesper.RuntimeFrames.admitTargetFrame
      ⟨page.toNat, 2 * page.toNat, s.«len».toNat, map.toNat, schedLow, schedHigh⟩ = true := by
  obtain ⟨whole, four, _, mapLen⟩ := stack_plan_layout bytes page k hk hk' hPage s h
  have pageLow : 2 ^ 12 ≤ page.toNat := hPage ▸ Nat.pow_le_pow_right (by decide) hk
  have aligned : 16 ∣ page.toNat :=
    hPage ▸ Nat.pow_dvd_pow 2 (show 4 ≤ k by omega)
  have top : 16 ∣ map.toNat + 2 * page.toNat + s.«len».toNat :=
    Nat.dvd_add (Nat.dvd_add (Nat.dvd_trans aligned (Nat.dvd_of_mod_eq_zero hMap))
      (Nat.dvd_trans aligned (Nat.dvd_mul_left _ _)))
      (Nat.dvd_trans aligned (Nat.dvd_of_mod_eq_zero whole))
  simp only [Vesper.RuntimeFrames.admitTargetFrame, Vesper.RuntimeFrames.DriverFrameReservation.stackTop,
    Vesper.RuntimeFrames.minPageBytes, Vesper.RuntimeFrames.stackAlignBytes, Bool.and_eq_true,
    decide_eq_true_eq]
  have apart' : map.toNat + 2 * page.toNat + s.«len».toNat ≤ schedLow ∨ schedHigh ≤ map.toNat := by
    omega
  refine ⟨⟨⟨⟨?_, ?_⟩, ?_⟩, ?_⟩, ?_⟩ <;>
    first
      | omega
      | exact decide_eq_true (by omega)
      | exact decide_eq_true (Nat.mod_eq_zero_of_dvd top)

/-! ## Stale handles (`wheel.ves`) -/

/-- The check reads only the capacity and two words of the entry. -/
private theorem check_reads (a b : «Vesper».«WheelCore») (index generation : UInt64)
    (capacity : a.«capacity» = b.«capacity»)
    (stored : «Vesper».«at» a.«e» («Vesper».«ix» index 3) = «Vesper».«at» b.«e» («Vesper».«ix» index 3))
    (list : «Vesper».«at» a.«e» («Vesper».«ix» index 6) = «Vesper».«at» b.«e» («Vesper».«ix» index 6)) :
    «Vesper».«WheelCore::check» a index generation =
      «Vesper».«WheelCore::check» b index generation := by
  simp [«Vesper».«WheelCore::check», capacity, stored, list]

private theorem at_setIfInBounds_ne (e : Array UInt64) (written : Nat) (value read : UInt64)
    (apart : written ≠ read.toNat) :
    «Vesper».«at» (e.setIfInBounds written value) read = «Vesper».«at» e read := by
  simp [«Vesper».«at», Id.run, pure, Array.getElem?_setIfInBounds_ne apart]

private theorem ix_toNat (index field : UInt64) (hIndex : index.toNat < 2 ^ 32)
    (hField : field.toNat < 8) :
    («Vesper».«ix» index field).toNat = index.toNat * 8 + field.toNat := by
  have eight : (8 : UInt64).toNat = 8 := rfl
  have word : «Vesper».«ix» index field = index * 8 + field := by
    simp [«Vesper».«ix», Id.run, pure]
  rw [word, UInt64.toNat_add, UInt64.toNat_mul, eight]
  omega

private theorem release_words (w : «Vesper».«WheelCore») (index : UInt64) :
    («Vesper».«WheelCore::release» w index).2.«capacity» = w.«capacity» ∧
    («Vesper».«WheelCore::release» w index).2.«e» =
      (((w.«e».setIfInBounds («Vesper».«ix» index 3).toNat
          («Vesper».«at» w.«e» («Vesper».«ix» index 3) + 1)).setIfInBounds
        («Vesper».«ix» index 6).toNat «Vesper».«nil»).setIfInBounds
        («Vesper».«ix» index 4).toNat «Vesper».«nil»).setIfInBounds
        («Vesper».«ix» index 5).toNat w.«free_head» := by
  simp [«Vesper».«WheelCore::release», Id.run, pure]

/-- After an entry is released, the handle that named it is stale. -/
theorem released_handle_is_stale (w : «Vesper».«WheelCore») (index : UInt64)
    (hIndex : index < w.«capacity») (hRoom : 8 * w.«capacity».toNat ≤ w.«e».size)
    (hSmall : w.«capacity».toNat ≤ 2 ^ 32) :
    «Vesper».«WheelCore::check» («Vesper».«WheelCore::release» w index).2 index
      («Vesper».«at» w.«e» («Vesper».«ix» index 3)) = some .«Stale» := by
  have bound := UInt64.lt_iff_toNat_lt.mp hIndex
  have small : index.toNat < 2 ^ 32 := by omega
  have live : ¬w.«capacity» ≤ index := UInt64.not_le.mpr hIndex
  have six : («Vesper».«ix» index 6).toNat = index.toNat * 8 + 6 := ix_toNat index 6 small (by decide)
  have five : («Vesper».«ix» index 5).toNat = index.toNat * 8 + 5 := ix_toNat index 5 small (by decide)
  have four : («Vesper».«ix» index 4).toNat = index.toNat * 8 + 4 := ix_toNat index 4 small (by decide)
  obtain ⟨capacity, words⟩ := release_words w index
  have freed : «Vesper».«at» («Vesper».«WheelCore::release» w index).2.«e»
      («Vesper».«ix» index 6) = «Vesper».«nil» := by
    have inBounds : index.toNat * 8 + 6 < w.«e».size := by omega
    rw [words, at_setIfInBounds_ne _ _ _ _ (by omega), at_setIfInBounds_ne _ _ _ _ (by omega)]
    simp [«Vesper».«at», Id.run, pure, six, «Vesper».«Option::unwrap_or», inBounds]
  simp [«Vesper».«WheelCore::check», Id.run, pure, capacity, live, freed]

/-- A handle whose generation is not the entry's is rejected, so a released
handle stays stale while the entry is reused. -/
theorem other_generation_is_stale (w : «Vesper».«WheelCore») (index generation : UInt64)
    (hIndex : index < w.«capacity»)
    (differs : «Vesper».«at» w.«e» («Vesper».«ix» index 3) ≠ generation) :
    «Vesper».«WheelCore::check» w index generation = some .«Stale» := by
  have live : ¬w.«capacity» ≤ index := UInt64.not_le.mpr hIndex
  simp [«Vesper».«WheelCore::check», Id.run, pure, live, differs]

/-- Each release gives the entry its next generation. -/
theorem release_advances_generation (w : «Vesper».«WheelCore») (index : UInt64)
    (hIndex : index < w.«capacity») (hRoom : 8 * w.«capacity».toNat ≤ w.«e».size)
    (hSmall : w.«capacity».toNat ≤ 2 ^ 32) :
    «Vesper».«at» («Vesper».«WheelCore::release» w index).2.«e» («Vesper».«ix» index 3) =
      «Vesper».«at» w.«e» («Vesper».«ix» index 3) + 1 := by
  have bound := UInt64.lt_iff_toNat_lt.mp hIndex
  have small : index.toNat < 2 ^ 32 := by omega
  have three : («Vesper».«ix» index 3).toNat = index.toNat * 8 + 3 := ix_toNat index 3 small (by decide)
  have four : («Vesper».«ix» index 4).toNat = index.toNat * 8 + 4 := ix_toNat index 4 small (by decide)
  have five : («Vesper».«ix» index 5).toNat = index.toNat * 8 + 5 := ix_toNat index 5 small (by decide)
  have six : («Vesper».«ix» index 6).toNat = index.toNat * 8 + 6 := ix_toNat index 6 small (by decide)
  have inBounds : index.toNat * 8 + 3 < w.«e».size := by omega
  rw [(release_words w index).2, at_setIfInBounds_ne _ _ _ _ (by omega),
    at_setIfInBounds_ne _ _ _ _ (by omega), at_setIfInBounds_ne _ _ _ _ (by omega)]
  simp [«Vesper».«at», Id.run, pure, three, «Vesper».«Option::unwrap_or», inBounds]

/-- Releasing one entry leaves every other handle's answer as it was. -/
theorem release_keeps_other_handles (w : «Vesper».«WheelCore») (index other generation : UInt64)
    (hIndex : index < w.«capacity») (hOther : other < w.«capacity») (ne : other ≠ index)
    (hSmall : w.«capacity».toNat ≤ 2 ^ 32) :
    «Vesper».«WheelCore::check» («Vesper».«WheelCore::release» w index).2 other generation =
      «Vesper».«WheelCore::check» w other generation := by
  have bound := UInt64.lt_iff_toNat_lt.mp hIndex
  have otherBound := UInt64.lt_iff_toNat_lt.mp hOther
  have small : index.toNat < 2 ^ 32 := by omega
  have otherSmall : other.toNat < 2 ^ 32 := by omega
  have distinct : other.toNat ≠ index.toNat := fun same => ne (UInt64.toNat_inj.mp same)
  have three : («Vesper».«ix» index 3).toNat = index.toNat * 8 + 3 := ix_toNat index 3 small (by decide)
  have four : («Vesper».«ix» index 4).toNat = index.toNat * 8 + 4 := ix_toNat index 4 small (by decide)
  have five : («Vesper».«ix» index 5).toNat = index.toNat * 8 + 5 := ix_toNat index 5 small (by decide)
  have six : («Vesper».«ix» index 6).toNat = index.toNat * 8 + 6 := ix_toNat index 6 small (by decide)
  have otherThree : («Vesper».«ix» other 3).toNat = other.toNat * 8 + 3 :=
    ix_toNat other 3 otherSmall (by decide)
  have otherSix : («Vesper».«ix» other 6).toNat = other.toNat * 8 + 6 :=
    ix_toNat other 6 otherSmall (by decide)
  obtain ⟨capacity, words⟩ := release_words w index
  apply check_reads _ _ _ _ capacity <;>
    rw [words, at_setIfInBounds_ne _ _ _ _ (by omega), at_setIfInBounds_ne _ _ _ _ (by omega),
      at_setIfInBounds_ne _ _ _ _ (by omega), at_setIfInBounds_ne _ _ _ _ (by omega)]

/-! ## Suffixed literals in the parser (`util.ves`) -/

/-- The value of the two words of a literal's magnitude. -/
def magnitude (hi lo : UInt64) : Nat := hi.toNat * 2 ^ 64 + lo.toNat

private theorem all_set_words :
    «Vesper».«all_set» 7 = (127, 0) ∧ «Vesper».«all_set» 8 = (255, 0) ∧
    «Vesper».«all_set» 15 = (32767, 0) ∧ «Vesper».«all_set» 16 = (65535, 0) ∧
    «Vesper».«all_set» 31 = (2147483647, 0) ∧ «Vesper».«all_set» 32 = (4294967295, 0) ∧
    «Vesper».«all_set» 63 = (9223372036854775807, 0) ∧
    «Vesper».«all_set» 64 = (18446744073709551615, 0) ∧
    «Vesper».«all_set» 127 = (18446744073709551615, 9223372036854775807) ∧
    «Vesper».«all_set» 128 = (18446744073709551615, 18446744073709551615) := by decide

/-- The parser accepts a suffixed literal exactly when its value is in the
range of the suffix, with or without a `-` before it. -/
theorem suffixed_literal_fits_iff_in_range (w : IntWidth) (negated : Bool) (hi lo : UInt64) :
    «Vesper».«suffixed_magnitude_fits» (UInt64.ofNat w.bits) w.isSigned negated hi lo = true ↔
      inRange w (if negated then -(magnitude hi lo : Int) else (magnitude hi lo : Int)) := by
  obtain ⟨a7, a8, a15, a16, a31, a32, a63, a64, a127, a128⟩ := all_set_words
  have loBound := lo.toNat_lt
  have hiBound := hi.toNat_lt
  have hiZero : hi = 0 ↔ hi.toNat = 0 := by rw [← UInt64.toNat_inj]; rfl
  have loZero : lo = 0 ↔ lo.toNat = 0 := by rw [← UInt64.toNat_inj]; rfl
  have less : ∀ x : UInt64, x ≠ 0 → (x - 1).toNat = x.toNat - 1 := by
    intro x nonzero
    have : x.toNat ≠ 0 := fun h => nonzero (UInt64.toNat_inj.mp h)
    have one : (1 : UInt64).toNat = 1 := rfl
    rw [UInt64.toNat_sub_of_le _ _ (UInt64.le_iff_toNat_le.mpr (by omega)), one]
  cases w <;> cases negated <;>
    simp [«Vesper».«suffixed_magnitude_fits», IntWidth.bits, IntWidth.isSigned, inRange,
      magnitude, Id.run, pure, a7, a8, a15, a16, a31, a32, a63, a64, a127, a128] <;>
    by_cases hz : hi = 0 <;> (try have := mt hiZero.mpr hz) <;> (try have := less hi hz) <;>
    by_cases lz : lo = 0 <;> (try have := mt loZero.mpr lz) <;> (try have := less lo lz) <;>
    (try simp [hz, lz, UInt64.lt_iff_toNat_lt, UInt64.le_iff_toNat_le, ← UInt64.toNat_inj])
  all_goals (repeat' split)
  all_goals (try simp [UInt64.lt_iff_toNat_lt, UInt64.le_iff_toNat_le, ← UInt64.toNat_inj])
  all_goals (intros; omega)

/-- The parser's range rule for a suffixed literal agrees with the type
checker's. A `-` before zero leaves it zero. -/
theorem suffixed_literal_matches_checker (w : IntWidth) (negated : Bool) (hi lo : UInt64) :
    «Vesper».«suffixed_magnitude_fits» (UInt64.ofNat w.bits) w.isSigned negated hi lo =
      «Vesper».«fits_width» (UInt32.ofNat w.bits) (!w.isSigned)
        ⟨negated && !(hi == 0 && lo == 0), lo, hi⟩ := by
  have hiZero : hi = 0 ↔ hi.toNat = 0 := by rw [← UInt64.toNat_inj]; rfl
  have loZero : lo = 0 ↔ lo.toNat = 0 := by rw [← UInt64.toNat_inj]; rfl
  have value : litValue ⟨negated && !(hi == 0 && lo == 0), lo, hi⟩ =
      if negated then -(magnitude hi lo : Int) else (magnitude hi lo : Int) := by
    by_cases zero : hi = 0 ∧ lo = 0
    · obtain ⟨rfl, rfl⟩ := zero
      cases negated <;> simp [litValue, magnitude]
    · have both : (hi == 0 && lo == 0) = false := by simpa using zero
      cases negated <;> simp [litValue, magnitude, both]
  have nonzero : (negated && !(hi == 0 && lo == 0)) = true → hi ≠ 0 ∨ lo ≠ 0 := by
    intro h
    by_cases zero : hi = 0 ∧ lo = 0
    · obtain ⟨rfl, rfl⟩ := zero
      simp at h
    · exact Decidable.not_and_iff_or_not.mp zero
  rw [Bool.eq_iff_iff, suffixed_literal_fits_iff_in_range,
    fits_width_iff_in_range w _ nonzero, value]

/-! ## Stack frames in the RISC-V and AArch64 encoder (`bare.ves`) -/

open Vesper.ArenaLoweringModel (LinkedFrame LiveHome ScopeInvariant alignUp)

private theorem alignUp_eq_round (n a : Nat) (pos : 0 < a) :
    alignUp n a = (n + a - 1) / a * a := by
  unfold alignUp
  dsimp only
  have split := Nat.div_add_mod n a
  have below := Nat.mod_lt n pos
  split
  · rename_i zero
    have shape : n + a - 1 = a * (n / a) + (a - 1) := by omega
    rw [shape, Nat.mul_add_div pos, Nat.div_eq_of_lt (by omega : a - 1 < a), Nat.add_zero,
      Nat.mul_comm]
    omega
  · rename_i nonzero
    have shape : n + a - 1 = a * (n / a + 1) + (n % a - 1) := by
      rw [Nat.mul_add, Nat.mul_one]; omega
    rw [shape, Nat.mul_add_div pos, Nat.div_eq_of_lt (by omega : n % a - 1 < a), Nat.add_zero,
      Nat.mul_comm, Nat.mul_add, Nat.mul_one]
    omega

/-- The encoder's mask rounding is the lowering model's `alignUp` for a
power-of-two alignment. -/
theorem aligned_eq_alignUp (n alignment : UInt64) (k : Nat) (hk : k < 64)
    (power : alignment.toNat = 2 ^ k) (fits : n.toNat + alignment.toNat ≤ 2 ^ 64) :
    («Vesper».«aligned» n alignment).toNat = alignUp n.toNat alignment.toNat := by
  have pos : 0 < 2 ^ k := Nat.two_pow_pos k
  have one : (1 : UInt64).toNat = 1 := rfl
  have mask : ~~~(alignment - 1) = -alignment := by
    apply UInt64.eq_of_toBitVec_eq
    simp only [UInt64.toBitVec_not, UInt64.toBitVec_sub, UInt64.toBitVec_neg]
    rw [BitVec.not_eq_neg_add]
    show -(alignment.toBitVec - 1) - 1 = -alignment.toBitVec
    bv_omega
  have less : (alignment - 1).toNat = alignment.toNat - 1 := by
    rw [UInt64.toNat_sub_of_le _ _ (UInt64.le_iff_toNat_le.mpr (by omega)), one]
  have sum : (n + (alignment - 1)).toNat = n.toNat + alignment.toNat - 1 := by
    rw [UInt64.toNat_add, less, Nat.mod_eq_of_lt (by omega)]
    omega
  have code : «Vesper».«aligned» n alignment = (n + (alignment - 1)) &&& -alignment := by
    rw [← mask]
    simp [«Vesper».«aligned», Id.run, pure]
  rw [code, round_down_toNat _ _ k hk power, sum, alignUp_eq_round _ _ (by omega), power]

/-- A value's home is eight bytes wide, at eight times its index. -/
private theorem home_toNat (v : UInt32) : («Vesper».«home» v).toNat = v.toNat * 8 := by
  have bound := v.toNat_lt
  have code : «Vesper».«home» v = UInt64.ofInt (v.toNat : Int) * 8 := by
    simp [«Vesper».«home», «Vesper».«w», Id.run, pure]
  have wide : (UInt64.ofInt (v.toNat : Int)).toNat = v.toNat := by
    simp [UInt64.ofInt]
    omega
  have eight : (8 : UInt64).toNat = 8 := rfl
  rw [code, UInt64.toNat_mul, wide, eight, Nat.mod_eq_of_lt (by omega)]

/-- The homes the encoder gives SSA values, at `outgoing + home v`, satisfy the
lowering model's scope invariant in any linked frame that holds them: they are
word aligned, inside the spill area and pairwise disjoint. -/
theorem value_homes_satisfy_scope_invariant (f : LinkedFrame) (outgoing : UInt64) (count : UInt32)
    (words : outgoing.toNat % 8 = 0)
    (holds : outgoing.toNat + count.toNat * 8 ≤ f.spillBytes)
    (fits : f.spillBytes < 2 ^ 64)
    (homes : List (Nat × LiveHome))
    (assigned : ∀ n off, (n, LiveHome.spill off) ∈ homes →
      ∃ v : UInt32, v < count ∧ n = v.toNat ∧ off = (outgoing + «Vesper».«home» v).toNat) :
    ScopeInvariant f homes := by
  have place : ∀ v : UInt32, v < count →
      (outgoing + «Vesper».«home» v).toNat = outgoing.toNat + v.toNat * 8 := by
    intro v below
    have := UInt32.lt_iff_toNat_lt.mp below
    rw [UInt64.toNat_add, home_toNat, Nat.mod_eq_of_lt (by omega)]
  constructor
  · intro n off member
    obtain ⟨v, below, _, at_⟩ := assigned n off member
    have := UInt32.lt_iff_toNat_lt.mp below
    rw [at_, place v below]
    unfold Vesper.ArenaLoweringModel.wordAlignmentBytes
    omega
  · intro n₁ n₂ o₁ o₂ first second differ
    obtain ⟨v₁, below₁, name₁, at₁⟩ := assigned n₁ o₁ first
    obtain ⟨v₂, below₂, name₂, at₂⟩ := assigned n₂ o₂ second
    rw [at₁, at₂, place v₁ below₁, place v₂ below₂]
    unfold Vesper.ArenaLoweringModel.wordAlignmentBytes
    omega

/-- The frame the encoder reserves is 16-byte aligned and holds everything up to
the last slot, plus the two saved registers. -/
theorem frame_holds_slots_and_saved_registers (next : UInt64) (fits : next.toNat + 32 ≤ 2 ^ 64) :
    («Vesper».«aligned» (next + 16) 16).toNat % 16 = 0 ∧
      next.toNat + 16 ≤ («Vesper».«aligned» (next + 16) 16).toNat := by
  have sixteen : (16 : UInt64).toNat = 16 := rfl
  have sum : (next + 16).toNat = next.toNat + 16 := by
    rw [UInt64.toNat_add, sixteen, Nat.mod_eq_of_lt (by omega)]
  have rounded := aligned_eq_alignUp (next + 16) 16 4 (by decide) rfl (by omega)
  rw [rounded, sum, sixteen]
  have bounds := Vesper.ArenaLoweringModel.alignUp_ge_and_aligned (next.toNat + 16) 16 (by decide)
  exact ⟨bounds.2, bounds.1⟩

end Vesper.DecisionCorrespondence
