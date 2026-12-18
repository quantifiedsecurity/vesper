-- Joined after ViewCorrespondence.lean by the Chapter 1 sweep.
namespace Vesper.ElementCorrespondence
open ScopedMemory

/-- Entry zero means there is no view. The low word is a Wasm local
number, not a memory address. The stride distinguishes byte and word
elements. Even the largest local number carries into the high word only
until the decoder removes the sentinel bias. -/
theorem binding_roundtrip (address : UInt32) (byte : Bool) :
    let width := element_stride byte
    let entry := encode_element address width
    entry ≠ 0 ∧ decode_element entry = ⟨address, width⟩ := by
  have wide : UInt64.ofInt ↑address.toNat = address.toUInt64 := by
    have := address.toNat_lt
    simp [UInt64.ofInt, ← UInt64.toNat_inj]
    omega
  cases byte <;>
    simp [encode_element, decode_element, element_stride, Id.run, pure, wide, UInt32.ofInt,
      ← UInt32.toNat_inj, ← UInt64.toNat_inj, UInt64.toNat_add, UInt64.toNat_div]
  all_goals have := address.toNat_lt; omega

theorem binding_lookup (entries : Array UInt64) (slot : UInt64) :
    bound_element entries slot =
      match entries[slot.toNat]? with
      | some entry => if entry = 0 then none else some (decode_element entry)
      | none => none := by
  cases h : entries[slot.toNat]? <;> simp [bound_element, h, Id.run, pure]

theorem binding_loaded {entries : Array UInt64} {slot : UInt64} {address : UInt32}
    {byte : Bool} (stored : entries[slot.toNat]? = some (encode_element address (element_stride byte))) :
    bound_element entries slot = some ⟨address, element_stride byte⟩ := by
  obtain ⟨valid, exactEntry⟩ := binding_roundtrip address byte
  simp [binding_lookup, stored, valid, exactEntry]

open ViewCorrespondence

/-- A mutable element binding holds the local produced by the original
index. For both the fresh read and the writeback the backend emits a
load or store at that saved address with index zero. -/
def bindingRequest (entries : Array UInt64) (slot : UInt64)
    (locals : UInt32 → UInt64) (wide write : Bool) (value : UInt64) (lane : Nat) :
    Option Op := do
  let binding ← bound_element entries slot
  let code := (emit_element_address #[] wide binding.stride).2.toList
  let start ← executeAddress wide code [0, locals binding.address]
  let (store, bytes) ← decodeMemory (emit_element_memory #[] binding.stride write).2.toList
  if lane < bytes then
    if store then some (.store (start + lane) (value >>> UInt64.ofNat (bitsInByte * lane)).toUInt8)
    else some (.load (start + lane))
  else none

variable {entries : Array UInt64} {slot : UInt64} {address : UInt32} {locals : UInt32 → UInt64}
    {wide byte : Bool} {ptr index : UInt64}

theorem binding_access (stored : entries[slot.toNat]? = some (encode_element address (element_stride byte)))
    (saved : emittedAddress wide byte ptr index = some (locals address).toNat)
    (write : Bool) (value : UInt64) (lane : Nat) :
    bindingRequest entries slot locals wide write value lane =
      request wide byte ptr index write value lane := by
  have same : emittedAddress wide byte (locals address) 0 = emittedAddress wide byte ptr index := by
    rw [address_decoded] at saved
    rw [address_decoded, address_decoded, ← Option.some.inj saved]
    simp
  simp only [bindingRequest, binding_loaded stored]
  change request wide byte (locals address) 0 write value lane = _
  unfold request
  rw [same]

theorem binding_coverage {base : BitVec (width wide)} {count lo hi : Nat} {n : UInt64}
    {write : Bool} {value : UInt64} {lane : Nat} {op : Op}
    (buf : Buffer base byte count)
    (path : Nested wide byte base count lo hi ptr n)
    (passed : passes true index n)
    (stored : entries[slot.toNat]? = some (encode_element address (element_stride byte)))
    (saved : emittedAddress wide byte ptr index = some (locals address).toNat)
    (issued : bindingRequest entries slot locals wide write value lane = some op) :
    InSlice base (stepBytes wide byte) lo hi op ∧ op.writes = write := by
  rw [binding_access stored saved] at issued
  exact guarded_coverage buf path passed issued

end Vesper.ElementCorrespondence
