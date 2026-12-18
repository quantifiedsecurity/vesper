import FissionLinked
import FiberLease

namespace VesperProofs.Fission
open Vesper.FiberLease.Worker

/- AAPCS64, disjoint stack, mailbox and fixed read-only sections. Offsets
are in bytes. Pointers retain provenance across spills. The initial stack
and mailbox regions must be aligned, non-null, non-wrapping and disjoint
from the linked image and each other. -/
def page := 4096
def word := 8
def insn := 4
-- Maximum depth includes the worker and the deeper of its two post projections.
def workerFrame := 208
def postFrame := 192
def frame := workerFrame + postFrame
def packetSlot := 0
def stepOffset := word
def countIndex := 2
def packetOffset := countIndex * word
def firstCapture := packetOffset + word
def captureBytes := 2 * word
def secondCapture := firstCapture + captureBytes
def cellBytes := secondCapture + captureBytes
def sp := 31
def lr := 30
def modulus := 2 ^ 64

inductive Value where
  | bits (n : Nat)
  | stack (off : Nat)
  | cell (off : Nat)
  | register (r : Nat)
  | originalStack (i : Nat)
  | originalCell (i : Nat)
  | caller
  deriving DecidableEq, Repr

abbrev Bank := Nat → Value
structure State where
  pc : Nat
  reg : Bank
  stack : Bank
  cell : Bank
  calls : List Nat
  args : List Value := []

def put (bank : Bank) (i : Nat) (v : Value) : Bank :=
  fun j => if j == i then v else bank j

def Value.add (offset : Nat) : Value → Option Value
  | .bits n => some (.bits ((n + offset) % modulus))
  | .stack n => some (.stack (n + offset))
  | .cell n => some (.cell (n + offset))
  | _ => none

def State.set (s : State) (r : Nat) (v : Value) : State := {s with reg := put s.reg r v}

def State.read (s : State) : Value → Option Value
  | .stack i => if i % word = 0 ∧ i < frame then some (s.stack i) else none
  | .cell i => if i % word = 0 ∧ i < cellBytes then some (s.cell i) else none
  | .bits a =>
    if a % word != 0 then none
    else if a ≥ pads then (padsWords[(a - pads) / word]?).map Value.bits
    else if a ≥ got then (gotWords[(a - got) / word]?).map Value.bits
    else none
  | _ => none

def State.write (s : State) (v : Value) : Value → Option State
  | .stack i => if i % word = 0 ∧ i < frame then some {s with stack := put s.stack i v} else none
  | .cell i => if i % word = 0 ∧ i < cellBytes then some {s with cell := put s.cell i v} else none
  | _ => none

def State.call (s : State) (target : Nat) : State :=
  {s.set lr (.bits s.pc) with
    pc := target
    calls := target :: s.calls
    args := [s.reg 0, s.reg 1, s.reg 2, s.reg 3, s.reg 4]}

def regBits := 5
def regCount := 2 ^ regBits
def pairBits := 7
def adrBits := 19
def branchBits := 26
def immediate12 := 12
def adrLoShift := 29
def adrLoBits := 2
def regSourceShift := 16
def immediate16 := 16
def movRegMask := 0xffe0ffe0
def movReg := 0xaa0003e0
def movZeroMask := 0xffe00000
def movZero := 0xd2800000
def opcode10 := 0xffc00000
def addImm := 0x91000000
def subImm := 0xd1000000
def load := 0xf9400000
def store := 0xf9000000
def loadPair := 0xa9400000
def storePair := 0xa9000000
def cbzMask := 0xff000000
def cbz := 0xb4000000
def adrMask := 0x9f000000
def adrp := 0x90000000
def blMask := 0xfc000000
def bl := 0x94000000
def blrMask := 0xfffffc1f
def blr := 0xd63f0000
def ret := 0xd65f03c0

def field (op shift width : Nat) := op / 2 ^ shift % 2 ^ width

def relative (pc offset width scale : Nat) : Nat :=
  let span := 2 ^ width
  if offset < span / 2 then pc + offset * scale else pc - (span - offset) * scale

inductive Step where
  | go (s : State)
  | done (s : State)

/-- Decode an instruction at its linked address. Only positive pair offsets,
forward CBZ and positive ADRP offsets are needed in the linked fragment. -/
def step (code : List Nat) (s : State) : Option Step := do
  let pc := s.pc
  guard (pc ≥ text && pc % insn == 0)
  let op ← code[(pc - text) / insn]?
  let t := {s with pc := pc + insn}
  let rd := op % regCount
  let rn := field op regBits regBits
  let arg := s.reg rn
  let next := field op (regBits * 2) immediate12
  if op == ret then
    match s.reg lr with
    | .caller => return .done t
    | .bits a => return .go {t with pc := a}
    | _ => none
  else if op &&& blMask == bl then
    return .go (t.call (relative pc (field op 0 branchBits) branchBits insn))
  else if op &&& blrMask == blr then
    let .bits a := arg | none
    return .go (t.call a)
  else if op &&& cbzMask == cbz then
    guard (rd != sp)
    let offset := field op regBits adrBits
    guard (offset < 2 ^ (adrBits - 1))
    match s.reg rd with
    | .bits 0 => return .go {t with pc := pc + offset * insn}
    | .bits _ | .cell _ | .stack _ => return .go t
    | _ => none
  else if op &&& adrMask == adrp then
    guard (rd != sp)
    let hi := field op regBits adrBits
    let lo := field op adrLoShift adrLoBits
    guard (hi < 2 ^ (adrBits - 1))
    return .go (t.set rd (.bits ((pc / page + hi * 2 ^ adrLoBits + lo) * page)))
  else if op &&& opcode10 == addImm then
    return .go (t.set rd (← arg.add next))
  else if op &&& opcode10 == subImm then
    let .stack i := arg | none
    guard (i ≥ next)
    return .go (t.set rd (.stack (i - next)))
  else
    guard (rd != sp)
    if op &&& movZeroMask == movZero then
      return .go (t.set rd (.bits (field op regBits immediate16)))
    else if op &&& movRegMask == movReg then
      let src := field op regSourceShift regBits
      guard (src != sp)
      return .go (t.set rd (s.reg src))
    else if op &&& opcode10 == load then
      return .go (t.set rd (← s.read (← arg.add (next * word))))
    else if op &&& opcode10 == store then
      return .go (← t.write (s.reg rd) (← arg.add (next * word)))
    else
      let rt := field op (regBits * 2) regBits
      let offset := field op (regBits * 3) pairBits
      guard (rt != sp && rt != rd && offset < 2 ^ (pairBits - 1))
      let a ← arg.add (offset * word)
      let b ← a.add word
      if op &&& opcode10 == loadPair then
        return .go ((t.set rd (← s.read a)).set rt (← s.read b))
      else if op &&& opcode10 == storePair then
        return .go (← (← t.write (s.reg rd) a).write (s.reg rt) b)
      else none

def execute (code : List Nat) : Nat → State → Option State
  | 0, _ => none
  | fuel+1, s => do
    match ← step code s with
    | .done final => some final
    | .go next => execute code fuel next

def initial (regs stack cell : Bank) (early cancel posted : Bool) : State :=
  let x := put (put (put regs sp (.stack frame)) lr .caller) 0 (.bits early.toNat)
  let x := put (put x 1 (.bits cancel.toNat)) 2 (if posted then .cell 0 else .bits 0)
  ⟨entry, x, stack, cell, [], []⟩

-- A missing return or a branch cycle must fail, never truncate the trace.
def fuel := 128

-- The live inputs are booleans and an optional mailbox. All other
-- registers and memory words start as distinct symbols. A symbol can be
-- copied but cannot be used as a branch condition, integer or pointer.
def start (early late posted : Bool) :=
  initial Value.register Value.originalStack Value.originalCell early late posted

def resumeCleanup (code : List Nat) (s : State) : Option State := do
  let .bits ip := s.cell stepOffset | none
  let regs := put (put (put Value.register sp (.stack frame)) lr .caller) 0 (s.cell packetSlot)
  execute code fuel ⟨ip, regs, Value.originalStack, s.cell, [], []⟩

def calleeSaved := [19,20,21,22,23,24,25,26,27,28,29]
def slots := (List.range (cellBytes / word)).map (· * word)

structure Returned where
  value : Value
  preserved : List Value
  cell : List Value
  calls : List Nat
  deriving DecidableEq, Repr

def observe (s : State) : Returned :=
  ⟨s.reg 0, [s.reg sp, s.reg lr] ++ calleeSaved.map s.reg, slots.map s.cell, s.calls⟩

def outcome (code : List Nat) (early late posted : Bool) :=
  observe <$> execute code fuel (start early late posted)

def cleanupBody (code : List Nat) (early late : Bool) := do
  let s ← execute code fuel (start early late true)
  let t ← resumeCleanup code s
  return (observe t, t.args)

def saved := [Value.stack frame, Value.caller] ++ calleeSaved.map Value.register
def ticket := 7
def resumed := 35

def earlyCell : List Value :=
  [.cell packetOffset, .bits earlyStep, .bits 1, .bits ticket, .bits 0, .originalCell secondCapture, .originalCell (secondCapture + word)]

def lateCell : List Value :=
  [.cell packetOffset, .bits lateStep, .bits 2, .bits ticket, .bits 1, .bits ticket, .bits 0]

-- Calls are recorded newest first. The second cut holds two live tickets
-- and posts them in reverse order of acquisition.
def specification (early late posted : Bool) : Returned :=
  let original := slots.map Value.originalCell
  if early then
    ⟨.bits 0, saved, if posted then earlyCell else original, [if posted then reap else earlyBody, earlyPost]⟩
  else if late then
    ⟨.bits 0, saved, if posted then lateCell else original,
      [if posted then reap else lateBody, latePost, resume, earlyResume]⟩
  else
    ⟨.bits (ticket + resumed), saved, original, [resume, lateResume, resume, earlyResume]⟩
theorem reaches (early late posted : Bool) :
    outcome textWords early late posted = some (specification early late posted) := by
  cases early <;> cases late <;> cases posted <;> decide +kernel

def bodySpec (early : Bool) : Returned × List Value :=
  if early then
    (⟨.bits 0, saved, earlyCell, [earlyBody]⟩, [.bits 0, .cell firstCapture, .bits 0, .register 3, .register 4])
  else
    (⟨.bits 0, saved, lateCell, [lateBody]⟩, [.bits 0, .cell firstCapture, .bits 1, .cell secondCapture, .bits 0])

theorem posted_step (early late : Bool) (cancelled : early || late) :
    cleanupBody textWords early late = some (bodySpec early) := by
  cases early <;> cases late <;> first | contradiction | decide +kernel

def issued (code : List Nat) (early late : Bool) : Option Nat := do
  let output ← outcome code early late true
  let .bits n ← output.cell[countIndex]? | none
  return n

def operations (early : Bool) := if early then 1 else 2

theorem outstanding (early late : Bool) (cancelled : early || late) :
    issued textWords early late = some (operations early) := by
  unfold issued
  rw [reaches]
  cases early <;> cases late <;> first | contradiction | rfl

/-- Contract of the adapter: use the count in the posted packet for
admission. Invoke the stored step on the stored packet only after the
production poll guard accepts a batch from this generation. -/
def dispatch (code : List Nat) (p : Policy) (early late : Bool) (epoch : Nat)
    (events : List Input) : Option (Returned × List Value) := do
  let n ← issued code early late
  let s := run p (fresh epoch n) events
  match action p s (.poll true) with
  | .invoke _ _ => cleanupBody code early late
  | _ => none

theorem handoff (early late : Bool) (cancelled : early || late) (epoch : Nat)
    (events : List Input)
    (waiting : (run guards (fresh epoch (operations early)) events).owner = .ring) :
    ∃ p, parse source = some p ∧
      let callback := dispatch textWords p early late epoch events
      (AllTerminal epoch (operations early) events → callback = some (bodySpec early)) ∧
      (¬ AllTerminal epoch (operations early) events → callback = none) ∧
      ((advance p (run p (fresh epoch (operations early)) events) (.poll true)).owner = .free ↔
        AllTerminal epoch (operations early) events) := by
  refine ⟨guards, decoded, ?_⟩
  obtain ⟨ready, blocked, release⟩ := poll_history _ _ _ waiting true
  dsimp only [dispatch]
  rw [outstanding early late cancelled]
  constructor
  · intro ok
    simp [ready ok, posted_step early late cancelled]
  constructor
  · intro outstandingTicket
    simp [blocked outstandingTicket]
  simpa using release

def invalidInstruction := 0
def resumeWord := (resume - text) / insn

theorem corrupt_return :
    outcome (textWords.set resumeWord invalidInstruction) false false true = none := by decide +kernel

end VesperProofs.Fission
