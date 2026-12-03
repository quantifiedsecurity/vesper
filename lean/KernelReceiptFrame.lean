import KernelReceipt.Decode

/- The on-disk stream written by Coma's store_record consists of a 32-byte
   key, a tag, a little-endian u64 payload length and the payload. A request
   comes from the verification client, never from the untrusted stream. -/
namespace Vesper.Kernel.Frame

def digestBytes := 32
def wordBytes := 8
def headerBytes := digestBytes + 1 + wordBytes
def maxBytes := 16777216

def readWord (bytes : ByteArray) (pos : Nat) : Option Nat :=
  (Vesper.KernelReceipt.readLE64 bytes pos).map Prod.fst

structure Record where
  tag : UInt8
  payload : ByteArray
  next : Nat

def read (bytes expectedKey : ByteArray) (pos : Nat) : Option Record :=
  let start := pos + headerBytes
  if expectedKey.size = digestBytes ∧ start ≤ bytes.size ∧
      (bytes.extract pos (pos + digestBytes)).data = expectedKey.data then
    match readWord bytes (pos + digestBytes + 1) with
    | none => none
    | some size =>
      let stop := start + size
      if stop ≤ bytes.size then
        some ⟨bytes[pos + digestBytes]!, bytes.extract start stop, stop⟩
      else none
  else none

/-- A successful read binds the external key, the actual tag and exactly the
    declared payload bytes. Both the header and payload fit the input. -/
theorem read_sound {bytes key : ByteArray} {pos : Nat} {r : Record}
    (h : read bytes key pos = some r) :
    key.size = digestBytes ∧ pos + headerBytes ≤ bytes.size ∧
    (bytes.extract pos (pos + digestBytes)).data = key.data ∧
    ∃ n, readWord bytes (pos + digestBytes + 1) = some n ∧
      r.next = pos + headerBytes + n ∧ r.next ≤ bytes.size ∧
      r.payload = bytes.extract (pos + headerBytes) r.next ∧ r.tag = bytes[pos + digestBytes]! := by
  unfold read at h
  dsimp only at h
  split at h <;> try contradiction
  rename_i header
  cases hw : readWord bytes (pos + digestBytes + 1) with
  | none => simp only [hw] at h; contradiction
  | some n =>
    simp only [hw] at h
    split at h <;> try contradiction
    rename_i fits
    obtain rfl := Option.some.inj h
    exact ⟨header.1, header.2.1, header.2.2, n, rfl, rfl, fits, rfl, rfl⟩

structure Request (α : Type) where
  key : ByteArray
  claim : α

def consume (accepts : α → UInt8 → ByteArray → Bool) (bytes : ByteArray) :
    Nat → List (Request α) → Bool
  | pos, [] => pos == bytes.size
  | pos, req :: rest =>
    match read bytes req.key pos with
    | none => false
    | some r => accepts req.claim r.tag r.payload && consume accepts bytes r.next rest

def check (accepts : α → UInt8 → ByteArray → Bool) (qs : List (Request α))
    (bytes : ByteArray) : Bool :=
  !qs.isEmpty && bytes.size ≤ maxBytes && consume accepts bytes 0 qs

/-- Contiguous replay in request order, terminating at the exact end of file. -/
inductive Replay (accepts : α → UInt8 → ByteArray → Bool) (bytes : ByteArray) :
    Nat → List (Request α) → Prop where
  | finished : Replay accepts bytes bytes.size []
  | next {p req rest r} :
      read bytes req.key p = some r → accepts req.claim r.tag r.payload = true →
      Replay accepts bytes r.next rest → Replay accepts bytes p (req :: rest)

private theorem consume_trace {accepts : α → UInt8 → ByteArray → Bool} {bytes : ByteArray}
    {p : Nat} {qs : List (Request α)} (h : consume accepts bytes p qs = true) :
    Replay accepts bytes p qs := by
  induction qs generalizing p with
  | nil =>
    simp only [consume, beq_iff_eq] at h
    subst p
    exact .finished
  | cons req rest ih =>
    cases hr : read bytes req.key p with
    | none => simp only [consume, hr] at h; contradiction
    | some r =>
      simp only [consume, hr, Bool.and_eq_true_iff] at h
      exact .next hr h.1 (ih h.2)

theorem check_trace {accepts : α → UInt8 → ByteArray → Bool} {bytes : ByteArray}
    {qs : List (Request α)} (h : check accepts qs bytes = true) :
    Replay accepts bytes 0 qs :=
  consume_trace (Bool.and_eq_true_iff.mp h).2

private theorem consume_sound {accepts : α → UInt8 → ByteArray → Bool} {valid : α → Prop}
    (sound : ∀ q tag payload, accepts q tag payload = true → valid q)
    {bytes : ByteArray} {qs : List (Request α)} {pos : Nat}
    (h : consume accepts bytes pos qs = true) : ∀ q ∈ qs, valid q.claim := by
  induction qs generalizing pos with
  | nil => simp
  | cons head tail ih =>
    cases hr : read bytes head.key pos with
    | none => simp [consume, hr] at h
    | some r =>
      simp only [consume, hr, Bool.and_eq_true] at h
      intro q member
      rcases List.mem_cons.mp member with eq | later
      · subst q; exact sound _ _ _ h.1
      · exact ih h.2 q later

theorem check_sound {accepts : α → UInt8 → ByteArray → Bool} {valid : α → Prop}
    (sound : ∀ q tag payload, accepts q tag payload = true → valid q)
    {qs : List (Request α)} {bytes : ByteArray} (h : check accepts qs bytes = true) :
    ∀ q ∈ qs, valid q.claim :=
  by
    simp only [check, Bool.and_eq_true] at h
    exact consume_sound sound h.2

end Vesper.Kernel.Frame
