-- Joined after ElementTable.lean by the Chapter 1 sweep.
abbrev Vesper.Code.wide (c : Vesper.Code) : Bool := Vesper.«Code::is_wide» c

namespace Vesper.ElementCorrespondence
open ArenaCorrespondence TableEquations

abbrev Bytes := Array UInt8
abbrev LebAnswer := Unit × Bytes

/-- Each tag keeps exactly the live arguments of one emitted uleb block. -/
inductive LebPoint where
  | entry (out : Bytes) (v : UInt64)
  | init (out : Bytes) (v : UInt64)
  | small (out : Bytes) (v : UInt64)
  | big (out : Bytes) (v : UInt64)
  | start (out : Bytes) (v : UInt64)
  | step (v : UInt64) (out : Bytes)
  | done (out : Bytes) (u : Unit)
  | last (b : UInt8) (out : Bytes)
  | more (v : UInt64) (b : UInt8) (out : Bytes)
  | push (v : UInt64) (b : UInt8) (out : Bytes)

def lebBlock (s : LebPoint) (k : LebPoint → LebAnswer) : LebAnswer :=
  match s with
  | .entry o v => open_uleb (fun a b => k (.init a b)) o v
  | .init o v => «open_$block_uleb_0» (fun a b => k (.small a b)) (fun a b => k (.big a b)) o v
  | .small o v => «open_$block_uleb_1» o v
  | .big o v => «open_$block_uleb_2» (fun a b => k (.start a b)) o v
  | .start o v => «open_$block_uleb_3» (fun a b => k (.step a b)) o v
  | .step v o => «open_$block_uleb_5» (fun a b => k (.last a b)) (fun a b c => k (.more a b c)) v o
  | .done o u => «open_$block_uleb_6» o u
  | .last b o => «open_$block_uleb_7» (fun x y => k (.done x y)) b o
  | .more v b o => «open_$block_uleb_8» (fun x y z => k (.push x y z)) v b o
  | .push v b o => «open_$block_uleb_9» (fun x y => k (.step x y)) v b o

noncomputable def lebFuel (n : Nat) (s : LebPoint) : Option LebAnswer :=
  match s with
  | .entry o v => «uleb$fuel» n o v
  | .init o v => «$block_uleb_0$fuel» n o v
  | .small o v => «$block_uleb_1$fuel» n o v
  | .big o v => «$block_uleb_2$fuel» n o v
  | .start o v => «$block_uleb_3$fuel» n o v
  | .step v o => «$block_uleb_5$fuel» n v o
  | .done o u => «$block_uleb_6$fuel» n o u
  | .last b o => «$block_uleb_7$fuel» n b o
  | .more v b o => «$block_uleb_8$fuel» n v b o
  | .push v b o => «$block_uleb_9$fuel» n v b o

def lebPayloadBits : Nat := 7
def lebRadix : Nat := 2 ^ lebPayloadBits
def lebContinue : UInt8 := UInt8.ofNat lebRadix
def lebLimit : UInt64 := UInt64.ofNat lebRadix
def lebMask : UInt64 := UInt64.ofNat (lebRadix - 1)
def maxLocalDigits : Nat := 5

def lebLow (v : UInt64) := UInt8.ofInt (v &&& lebMask).toNat
def lebRest (v : UInt64) := v >>> (UInt64.ofNat lebPayloadBits)

private theorem leb_limit_encoding : (128 : UInt64) = lebLimit := rfl
private theorem leb_mask_encoding : lebMask.toNat = 127 := rfl
private theorem leb_shift : UInt64.ofInt 7 = UInt64.ofNat lebPayloadBits := rfl

theorem leb_step_fuel : FuelStep lebBlock lebFuel := by
  intro n s
  cases s with
  | entry o v => exact .inr ⟨.init o v, fun _ => rfl, rfl⟩
  | init o v =>
    by_cases h : v < lebLimit
    · refine Or.inr ⟨.small o v, ?_, ?_⟩
      · simp [lebBlock, «open_$block_uleb_0», leb_limit_encoding, h, Id.run, pure]
      · simp [lebFuel, «$block_uleb_0$fuel», leb_limit_encoding, h]
    · refine Or.inr ⟨.big o v, ?_, ?_⟩
      · simp [lebBlock, «open_$block_uleb_0», leb_limit_encoding, h, Id.run, pure]
      · simp [lebFuel, «$block_uleb_0$fuel», leb_limit_encoding, h]
  | small o v => exact .inl ⟨((), o.push (UInt8.ofInt v.toNat)), fun _ => rfl, rfl⟩
  | big o v => exact .inr ⟨.start o v, fun _ => rfl, rfl⟩
  | start o v => exact .inr ⟨.step v o, fun _ => rfl, rfl⟩
  | step v o =>
    by_cases h : v >>> (UInt64.ofNat lebPayloadBits) = 0
    · refine Or.inr ⟨.last (lebLow v) o, ?_, ?_⟩
      · simp [lebBlock, «open_$block_uleb_5», leb_shift, leb_mask_encoding, h, Id.run, pure, lebLow]
      · simp [lebFuel, «$block_uleb_5$fuel», leb_shift, leb_mask_encoding, h, lebLow]
    · refine Or.inr ⟨.more (lebRest v) (lebLow v) o, ?_, ?_⟩
      · simp [lebBlock, «open_$block_uleb_5», leb_shift, leb_mask_encoding, h, Id.run, pure, lebRest, lebLow]
      · simp [lebFuel, «$block_uleb_5$fuel», leb_shift, leb_mask_encoding, h, lebRest, lebLow]
  | done o u => exact .inl ⟨(u, o), fun _ => rfl, rfl⟩
  | last b o => exact .inr ⟨.done (o.push b) (), fun _ => rfl, rfl⟩
  | more v b o => exact .inr ⟨.push v b o, fun _ => rfl, rfl⟩
  | push v b o => exact .inr ⟨.step v (o.push (b ||| lebContinue)), fun _ => rfl, rfl⟩

private theorem leb_alt (w : LebAnswer) : ∃ x, w ≠ x := by
  refine ⟨((), w.2.push 0), fun h => ?_⟩
  have := congrArg (fun x : LebAnswer => x.2.size) h
  simp at this

theorem leb_run_iff (n : Nat) (s : LebPoint) (v : LebAnswer) :
    lebFuel n s = some v ↔ ∃ cost, cost ≤ n ∧ BlockRun lebBlock s cost v := by
  refine block_run_iff leb_alt ?_ leb_step_fuel n s v
  intro s
  cases s <;> rfl

theorem leb_digits (v : UInt64) :
    (lebLow v).toNat = v.toNat % lebRadix ∧
    (lebLow v ||| lebContinue).toNat = v.toNat % lebRadix + lebRadix ∧
    (lebRest v).toNat = v.toNat / lebRadix := by
  have mask : v.toNat &&& 127 = v.toNat % 128 := Nat.and_two_pow_sub_one_eq_mod v.toNat 7
  simp [lebLow, lebRest, UInt8.ofInt, mask, leb_mask_encoding, lebContinue,
    lebRadix, lebPayloadBits, Nat.shiftRight_eq_div_pow]
  have low : (↑v.toNat % 128 % 256 : Int).toNat % 256 = v.toNat % 128 := by omega
  rw [low]
  exact ⟨rfl, Nat.or_two_pow_eq_add_of_lt (n := 7) (by omega)⟩

def decodeLeb : List UInt8 → Option (Nat × List UInt8)
  | [] => none
  | b :: rest =>
    if b.toNat < lebRadix then some (b.toNat, rest)
    else do
      let (high, tail) ← decodeLeb rest
      pure (b.toNat - lebRadix + lebRadix * high, tail)

/-- Exact unsigned decoding on any continuation of the byte stream.
The upper bound excludes oversized encodings for Wasm local operands. -/
def LebExact (v : UInt64) (bytes : List UInt8) : Prop :=
  (∀ tail, decodeLeb (bytes ++ tail) = some (v.toNat, tail)) ∧
  (∀ n : Nat, v.toNat < lebRadix ^ (n + 1) → bytes.length ≤ n + 1)

private theorem leb_final {v : UInt64} {b : UInt8} (fits : v.toNat < lebRadix)
    (equal : b.toNat = v.toNat) : LebExact v [b] := by
  constructor
  · intro tail
    simp [decodeLeb, equal, fits]
  · intro n _
    simp

private theorem leb_continue {v : UInt64} {bytes : List UInt8}
    (more : lebRest v ≠ 0) (tail : LebExact (lebRest v) bytes) :
    LebExact v ((lebLow v ||| lebContinue) :: bytes) := by
  obtain ⟨_, digit, rest⟩ := leb_digits v
  constructor
  · intro next
    simp [decodeLeb, digit, tail.1 next, rest, Nat.mod_add_div]
    omega
  · intro n h
    cases n with
    | zero =>
      simp at h
      have := Nat.div_eq_of_lt h
      exact (more (UInt64.toNat_inj.mp (rest.trans this))).elim
    | succ n =>
      simp only [List.length_cons, Nat.succ_le_succ_iff]
      apply tail.2
      rw [rest, Nat.div_lt_iff_lt_mul (by decide : 0 < lebRadix)]
      rwa [← Nat.pow_succ]

theorem leb_loop (o : Bytes) (v : UInt64) :
    ∃ bytes : List UInt8, LebExact v bytes ∧
      BlockRun lebBlock (.step v o) (3 * bytes.length) ((), o ++ bytes.toArray) := by
  by_cases h : v >>> (UInt64.ofNat lebPayloadBits) = 0
  · obtain ⟨lo, _, rest⟩ := leb_digits v
    change lebRest v = 0 at h
    rw [h] at rest
    have fits : v.toNat < lebRadix := by unfold lebRadix lebPayloadBits at *; simp at rest; omega
    refine ⟨[lebLow v], leb_final fits (lo.trans (Nat.mod_eq_of_lt fits)), ?_⟩
    refine BlockRun.jump (t := .last (lebLow v) o) ?_
      (.jump (t := .done (o.push (lebLow v)) ()) (fun _ => rfl) (.done (fun _ => rfl)))
    unfold lebRest at h
    simp [lebBlock, «open_$block_uleb_5», leb_shift, leb_mask_encoding, h, Id.run, pure, lebLow]
  · have less : (lebRest v).toNat < v.toNat := by
      have := (leb_digits v).2.2
      have nz : (lebRest v).toNat ≠ 0 := fun eq => h (UInt64.toNat_inj.mp eq)
      unfold lebRadix lebPayloadBits at *
      omega
    let b := lebLow v ||| lebContinue
    obtain ⟨bytes, exactTail, run⟩ := leb_loop (o.push b) (lebRest v)
    refine ⟨b :: bytes, leb_continue h exactTail, ?_⟩
    rw [List.length_cons, Nat.mul_succ, List.toArray_cons, ← Array.append_assoc, ← Array.push_eq_append]
    refine BlockRun.jump (t := .more (lebRest v) (lebLow v) o) ?_
      (.jump (t := .push (lebRest v) (lebLow v) o) (fun _ => rfl)
        (.jump (t := .step (lebRest v) (o.push b)) (fun _ => rfl) run))
    simp [lebBlock, «open_$block_uleb_5», leb_shift, leb_mask_encoding, h, Id.run, pure, lebLow, lebRest]
termination_by v.toNat

-- The small path takes three blocks. Longer encodings enter the
-- loop after four blocks and execute three more for each byte.
def lebCost (v : UInt64) (bytes : List UInt8) := if v < lebLimit then 3 else 3 * bytes.length + 4

theorem leb_run (o : Bytes) (v : UInt64) :
    ∃ bytes : List UInt8, LebExact v bytes ∧
      BlockRun lebBlock (.entry o v) (lebCost v bytes) ((), o ++ bytes.toArray) := by
  by_cases small : v < lebLimit
  · have fits : v.toNat < lebRadix := small
    have eq : (UInt8.ofInt v.toNat).toNat = v.toNat := by
      simp [UInt8.ofInt]
      unfold lebRadix lebPayloadBits at fits
      omega
    refine ⟨_, leb_final fits eq, ?_⟩
    rw [lebCost, ite_eq_left small]
    refine BlockRun.jump (t := .init o v) (fun _ => rfl)
      (.jump (t := .small o v) ?_ (.done (fun _ => rfl)))
    simp [lebBlock, «open_$block_uleb_0», leb_limit_encoding, small, Id.run, pure]
  · obtain ⟨bytes, exactBytes, run⟩ := leb_loop o v
    refine ⟨bytes, exactBytes, ?_⟩
    rw [lebCost, ite_eq_right small]
    refine BlockRun.jump (t := .init o v) (fun _ => rfl)
      (.jump (t := .big o v) ?_ (.jump (t := .start o v) (fun _ => rfl)
        (.jump (t := .step v o) (fun _ => rfl) run)))
    simp [lebBlock, «open_$block_uleb_0», leb_limit_encoding, small, Id.run, pure]

noncomputable def lebBytes (o : Bytes) (v : UInt64) := Classical.choose (leb_run o v)

theorem leb_exact (o : Bytes) (v : UInt64) :
    LebExact v (lebBytes o v) ∧ BlockRun lebBlock (.entry o v) (lebCost v (lebBytes o v))
      ((), o ++ (lebBytes o v).toArray) :=
  Classical.choose_spec (leb_run o v)

noncomputable def lebResult (o : Bytes) (v : UInt64) : LebAnswer :=
  ((), o ++ (lebBytes o v).toArray)

noncomputable def emitImmediate (c : Code) (op : UInt8) (v : UInt64) :=
  «open_Code::op_u» («open_$block_Code::op_u_0» lebResult) c op v

theorem immediate_exact (c : Code) (op : UInt8) (v : UInt64) :
    let bytes := lebBytes (c.bytes.push op) v
    let result := emitImmediate c op v
    LebExact v bytes ∧
    result = ((), {c with count := c.count + 1, bytes := c.bytes.push op ++ bytes.toArray}) ∧
    ∀ n, lebCost v bytes ≤ n →
      «Code::op_u$fuel» (n + 1) c op v = some result := by
  obtain ⟨correct, run⟩ := leb_exact (c.bytes.push op) v
  refine ⟨correct, rfl, ?_⟩
  intro n enough
  have ok : «uleb$fuel» n (c.bytes.push op) v = some (lebResult (c.bytes.push op) v) :=
    (leb_run_iff n (.entry (c.bytes.push op) v) _).mpr ⟨_, enough, run⟩
  simp only [«Code::op_u$fuel», ok]
  rfl

@[match_pattern] def i64ExtendI32U : UInt8 := 173

theorem address_value (c : Code) :
    («Code::addr_value» c).2 =
      if c.wide then c else {c with bytes := c.bytes.push i64ExtendI32U, count := c.count + 1} := by
  cases w : «Code::is_wide» c <;>
    simp [Code.wide, «Code::addr_value», w, «Code::op», i64ExtendI32U, Id.run, pure]

noncomputable def localCode (c : Code) (save : Bool) (i : UInt32) :=
  if save then
    «open_Code::set» («open_$block_Code::set_0» emitImmediate) c i
  else
    «open_Code::get» («open_$block_Code::get_0» emitImmediate) c i

@[match_pattern] def localGet : UInt8 := 32
@[match_pattern] def localSet : UInt8 := 33

def decodeLocal : List UInt8 → Option (Bool × UInt32 × List UInt8)
  | [] => none
  | op :: bytes => do
    let (n, rest) ← decodeLeb bytes
    if n < UInt32.size ∧ (op = localSet ∨ op = localGet) then
      some (op == localSet, UInt32.ofNat n, rest)
    else none

def localOperand (save : Bool) := if save then localSet else localGet

theorem local_matches (c : Code) (save : Bool) (i : UInt32) :
    localCode c save i = emitImmediate c (localOperand save) i.toUInt64 := by
  have same : UInt64.ofInt i.toNat = i.toUInt64 := by
    have := i.toNat_lt
    simp [UInt64.ofInt, ← UInt64.toNat_inj]
    omega
  cases save <;>
    simp [localCode, «open_Code::get», «open_Code::set», «open_$block_Code::get_0»,
      «open_$block_Code::set_0», same, localOperand, localGet, localSet, Id.run, pure] <;> rfl

theorem local_exact (c : Code) (save : Bool) (i : UInt32) :
    let result := (localCode c save i).2
    ∃ bytes : List UInt8, bytes.length ≤ maxLocalDigits + 1 ∧
      result.bytes.toList = c.bytes.toList ++ bytes ∧
      result.count = c.count + 1 ∧ result.wide = c.wide ∧
      ∀ tail, decodeLocal (bytes ++ tail) = some (save, i, tail) := by
  rw [local_matches]
  let op := localOperand save
  let imm := lebBytes (c.bytes.push op) i.toUInt64
  obtain ⟨exactBytes, eq, _⟩ := immediate_exact c op i.toUInt64
  refine ⟨op :: imm, ?_, ?_, ?_, ?_, ?_⟩
  · have := exactBytes.2 (maxLocalDigits - 1) (by have := i.toNat_lt; simp [lebRadix, lebPayloadBits, maxLocalDigits]; omega)
    exact Nat.succ_le_succ this
  · simp [op, imm, eq]
  · rw [eq]
  · rw [eq]
    rfl
  · intro tail
    change decodeLocal (op :: (imm ++ tail)) = _
    have decoded : decodeLeb (imm ++ tail) = some (i.toNat, tail) := by
      simpa using exactBytes.1 tail
    simp [decodeLocal, decoded, i.toNat_lt, op, localOperand, localSet, localGet]
    cases save <;> rfl

noncomputable def localFuel (n : Nat) (c : Code) (save : Bool) (i : UInt32) :
    Option (Unit × Code) :=
  if save then «Code::set$fuel» n c i else «Code::get$fuel» n c i

theorem local_fuel (c : Code) (save : Bool) (i : UInt32) (n : Nat)
    (enough : lebCost i.toUInt64 (lebBytes (c.bytes.push (localOperand save)) i.toUInt64) ≤ n) :
    localFuel (n + 3) c save i = some (localCode c save i) := by
  have eq := (immediate_exact c (localOperand save) i.toUInt64).2.2 n enough
  have same : UInt64.ofInt i.toNat = i.toUInt64 := by
    have := i.toNat_lt
    simp [UInt64.ofInt, ← UInt64.toNat_inj]
    omega
  rw [local_matches]
  cases save <;>
    simp [localFuel, «Code::set$fuel», «Code::get$fuel», «$block_Code::get_0$fuel»,
      «$block_Code::set_0$fuel», same, localOperand, localGet, localSet] at eq ⊢ <;>
    rw [eq] <;> rfl

abbrev LocalValues := UInt32 → UInt64

def savedValues (before : LocalValues) (dest : UInt32) (value : Nat) : LocalValues :=
  fun i => if i = dest then UInt64.ofNat value else before i

def extendAddress (wide : Bool) (value : Nat) (rest : List UInt8) :
    Option (UInt64 × List UInt8) :=
  if wide then some (UInt64.ofNat value, rest)
  else match rest with
    | i64ExtendI32U :: tail => some ((UInt32.ofNat value).toUInt64, tail)
    | _ => none

def decodeSavedAddress (wide : Bool) (ptr index : UInt64) (body : List UInt8) :
    Option (UInt64 × List UInt8) := do
  let size := (addressCode wide (body.head? == some i64Add)).length
  let addr ← executeAddress wide (body.take size) [index, ptr]
  extendAddress wide addr (body.drop size)

def executeSave (wide : Bool) (locals : LocalValues) (code : List UInt8) :
    Option (LocalValues × List UInt8) := do
  let (false, base, afterBase) ← decodeLocal code | none
  let (false, index, body) ← decodeLocal afterBase | none
  let (value, next) ← decodeSavedAddress wide (locals base) (locals index) body
  let (true, target, tail) ← decodeLocal next | none
  some (fun i => if i = target then value else locals i, tail)

noncomputable def elementAddress (c : Code) (base index : UInt32) (stride : UInt64) :=
  «open_Code::element_addr»
    («open_$block_Code::element_addr_0» (fun state => localCode state false)) c base index stride

noncomputable def saveAddress (c : Code) (base index target : UInt32) (byte : Bool) : Code :=
  («open_Code::save_element_addr»
    («open_$block_Code::save_element_addr_0» elementAddress (fun state => localCode state true))
    c base index (element_stride byte) target).2

theorem save_sequence (c : Code) (base index target : UInt32) (byte : Bool) :
    saveAddress c base index target byte =
      let ptr := (localCode c false base).2
      let idx := (localCode ptr false index).2
      let (count, bytes) := emit_element_address idx.bytes («Code::is_wide» idx) (element_stride byte)
      let widened := («Code::addr_value» {idx with bytes := bytes, count := idx.count + count}).2
      (localCode widened true target).2 := by
  rfl

-- Two CFG blocks for a local, then the immediate encoder and the
-- longest legal unsigned LEB128 encoding of a local number.
def localBudget : Nat := 3 + (3 * maxLocalDigits + 4)

private theorem local_ready (c : Code) (save : Bool) (i : UInt32) (n : Nat)
    (enough : localBudget ≤ n) :
    localFuel n c save i = some (localCode c save i) := by
  obtain ⟨exactBytes, _⟩ := leb_exact (c.bytes.push (localOperand save)) i.toUInt64
  have bound := exactBytes.2 (maxLocalDigits - 1) (by
    have := i.toNat_lt
    simp [lebRadix, lebPayloadBits, maxLocalDigits]
    omega)
  unfold localBudget maxLocalDigits at enough
  unfold maxLocalDigits at bound
  rw [show n = n - 3 + 3 by omega]
  apply local_fuel
  unfold lebCost
  split <;> omega

theorem element_fuel (c : Code) (base index : UInt32) (stride : UInt64) (n : Nat)
    (enough : localBudget ≤ n) :
    «Code::element_addr$fuel» (n+1) c base index stride =
      some (elementAddress c base index stride) := by
  have p := local_ready c false base n enough
  have i := local_ready (localCode c false base).2 false index n enough
  simp only [localFuel, Bool.false_eq_true, ↓reduceIte] at p i
  simp only [«Code::element_addr$fuel», p, Option.bind_eq_bind, Option.bind_some]
  erw [i]
  rfl

theorem save_fuel (c : Code) (base index target : UInt32) (byte : Bool) (n : Nat)
    (enough : localBudget ≤ n) :
    «Code::save_element_addr$fuel» (n+2) c base index (element_stride byte) target =
      some ((), saveAddress c base index target byte) := by
  let addr := (elementAddress c base index (element_stride byte)).2
  have store := local_ready («Code::addr_value» addr).2 true target (n+1) (by omega)
  simp only [localFuel, addr, ↓reduceIte] at store
  simp only [«Code::save_element_addr$fuel», element_fuel c base index _ n enough,
    Option.bind_eq_bind, Option.bind_some, store]
  rfl

def extension (wide : Bool) : List UInt8 := if wide then [] else [i64ExtendI32U]

theorem extension_exact (c : Code) :
    («Code::addr_value» c).2.bytes.toList = c.bytes.toList ++ extension c.wide := by
  rw [address_value]
  cases w : c.wide <;> simp [extension]

theorem decoded_address_prefix (wide byte : Bool) (ptr index : UInt64)
    (tail : List UInt8) :
    let body := addressCode wide byte ++ (extension wide ++ tail)
    decodeSavedAddress wide ptr index body =
        (emittedAddress wide byte ptr index).map (fun a => (UInt64.ofNat a, tail)) := by
  unfold emittedAddress
  rw [(address_emission #[] wide byte).1, Array.toList_empty, List.nil_append]
  have extend (x : UInt64) :
      some ((UInt32.ofNat x.toUInt32.toNat).toUInt64, tail) =
      some (UInt64.ofNat x.toUInt32.toNat, tail) := by
    simp [← UInt64.toNat_inj]
    omega
  cases wide
  · cases byte
    · exact extend (ptr + (index <<< wordLog.toUInt64))
    · exact extend (ptr + index)
  · cases byte <;> rfl

theorem save_emission (c : Code) (base index target : UInt32) (byte : Bool) :
    ∃ bytes : List UInt8, (saveAddress c base index target byte).bytes.toList =
      c.bytes.toList ++ bytes ∧
      ∀ locals tail, executeSave c.wide locals (bytes ++ tail) =
        (emittedAddress c.wide byte (locals base) (locals index)).map
          (fun a => (savedValues locals target a, tail)) := by
  let ptr := (localCode c false base).2
  let idx := (localCode ptr false index).2
  let addr := emit_element_address idx.bytes («Code::is_wide» idx) (element_stride byte)
  let before := {idx with bytes := addr.2, count := idx.count + addr.1}
  let widened := («Code::addr_value» before).2
  obtain ⟨p, _, ptrBytes, _, ptrWide, readBase⟩ := local_exact c false base
  obtain ⟨i, _, idxBytes, _, idxWide, readIndex⟩ := local_exact ptr false index
  obtain ⟨s, _, dstBytes, _, _, save⟩ := local_exact widened true target
  have same : idx.wide = c.wide := idxWide.trans ptrWide
  have arithmetic : before.bytes.toList = idx.bytes.toList ++ addressCode c.wide byte := by
    rw [← same]
    exact (address_emission idx.bytes idx.wide byte).1
  have wide : before.wide = c.wide := same
  refine ⟨p ++ i ++ addressCode c.wide byte ++ extension c.wide ++ s, ?_, ?_⟩
  · rw [save_sequence]
    change (localCode widened true target).2.bytes.toList = _
    rw [dstBytes, show widened.bytes.toList = _ from extension_exact before,
      arithmetic, wide]
    change idx.bytes.toList = _ at idxBytes
    change ptr.bytes.toList = _ at ptrBytes
    rw [idxBytes, ptrBytes]
    simp [List.append_assoc]
  · intro locals tail
    simp [executeSave, List.append_assoc, readBase, readIndex, decoded_address_prefix,
      address_decoded, save]
    rfl

theorem saved_value (c : Code) (base index target : UInt32) (byte : Bool)
    (locals : LocalValues) :
    ∃ bytes : List UInt8, ∃ after : LocalValues,
      (saveAddress c base index target byte).bytes.toList = c.bytes.toList ++ bytes ∧
      (∀ tail, executeSave c.wide locals (bytes ++ tail) = some (after, tail)) ∧
      (∀ i, i ≠ target → after i = locals i) ∧
      emittedAddress c.wide byte (locals base) (locals index) = some (after target).toNat := by
  obtain ⟨bytes, emitted, run⟩ := save_emission c base index target byte
  let a := ((locals base).toNat + (locals index).toNat * stride byte) % 2 ^ width c.wide
  have fits : a < UInt64.size := by
    have bound := Nat.mod_lt ((locals base).toNat + (locals index).toNat * stride byte)
      (Nat.pow_pos (by decide) : 0 < 2 ^ width c.wide)
    change a < _ at bound
    cases w : c.wide <;> simp [w, width] at bound <;> unfold UInt64.size <;> omega
  refine ⟨bytes, savedValues locals target a, emitted, ?_, ?_, ?_⟩
  · intro tail
    rw [run, address_decoded]
    rfl
  · intro i other
    simp [savedValues, other]
  · rw [address_decoded]
    change some a = _
    simp [savedValues, Nat.mod_eq_of_lt fits]

/-- The two recorded tables select the saved local for every emitted load or store lane. -/
theorem saved_access {values recorded names bound : Entries}
    {id slot target : UInt32} {byte : Bool} {n m : Nat}
    (c : Code) (base index : UInt32) (locals : LocalValues)
    (fits : values.size < UInt64.size) (slots : names.size < UInt64.size)
    (record : «set64$fuel» n values id (encode_element target (element_stride byte)) =
      some ((), recorded))
    (install : «set64$fuel» m names slot (u64_at recorded id.toUInt64) = some ((), bound)) :
    ∃ bytes : List UInt8, ∃ after : LocalValues,
      (saveAddress c base index target byte).bytes.toList = c.bytes.toList ++ bytes ∧
      (∀ tail, executeSave c.wide locals (bytes ++ tail) = some (after, tail)) ∧
      (∀ i, i ≠ target → after i = locals i) ∧
      ∀ write value lane,
        bindingRequest bound slot.toUInt64 after c.wide write value lane =
          request c.wide byte (locals base) (locals index) write value lane := by
  obtain ⟨bytes, after, emitted, run, frame, saved⟩ :=
    saved_value c base index target byte locals
  exact ⟨bytes, after, emitted, run, frame, fun write value lane =>
    (transferred_access fits slots record install saved write value lane).2.2⟩

end Vesper.ElementCorrespondence
