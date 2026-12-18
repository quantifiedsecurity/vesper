/- Entire relocatable vesper_proto_nested symbols. The adjacent objects.rs
   test checks the bytes, symbol boundaries and park relocations for both
   Cranelift optimization levels. AArch64 ELF and Mach-O share a body. -/
namespace VesperProofs.NestedAllocation

local macro "allocation_recursion_budget " cmd:command : command =>
  `(command| set_option maxRecDepth 4096 in $cmd)
local macro "allocation_reduction_budget " cmd:command : command =>
  `(command| set_option maxHeartbeats 2000000 in $cmd)

def armCode : List UInt8 := [
  0xfd, 0x7b, 0xbf, 0xa9, 0xfd, 0x03, 0x00, 0x91, 0xfb, 0x73, 0xbf, 0xa9, 0xf8, 0x67, 0xbf, 0xa9,
  0x02, 0x18, 0x40, 0xf9, 0x42, 0x04, 0x40, 0xf9, 0x58, 0x10, 0x40, 0xf9, 0x43, 0x18, 0x40, 0xf9,
  0x42, 0x1c, 0x40, 0xf9, 0x18, 0x24, 0x00, 0xf9, 0x83, 0x00, 0x80, 0x52, 0x03, 0x50, 0x00, 0xb9,
  0x04, 0x00, 0x80, 0x52, 0x04, 0x54, 0x00, 0xb9, 0x01, 0x2c, 0x00, 0xf9, 0x01, 0x30, 0x00, 0xf9,
  0xfb, 0x03, 0x01, 0xaa, 0x07, 0x00, 0x00, 0x90, 0xe7, 0x00, 0x40, 0xf9, 0xfc, 0x03, 0x00, 0xaa,
  0xe0, 0x00, 0x3f, 0xd6, 0xa0, 0x05, 0x00, 0xb4, 0x09, 0x0c, 0x40, 0xf9, 0x3f, 0x01, 0x18, 0xeb,
  0x41, 0x05, 0x00, 0x54, 0x0c, 0x00, 0x40, 0xb9, 0x18, 0x04, 0x40, 0xf9, 0x0d, 0x08, 0x40, 0xf9,
  0x9f, 0x01, 0x00, 0x71, 0xc0, 0x00, 0x00, 0x54, 0x9f, 0x05, 0x00, 0x71, 0x00, 0x05, 0x00, 0x54,
  0x9f, 0x09, 0x00, 0x71, 0xc0, 0x04, 0x00, 0x54, 0x20, 0x00, 0x00, 0x14, 0xb8, 0x11, 0x00, 0xf9,
  0x86, 0x1b, 0x40, 0xf9, 0xc6, 0x04, 0x40, 0xf9, 0xd9, 0x00, 0x40, 0xf9, 0xc7, 0x08, 0x40, 0xf9,
  0xc6, 0x0c, 0x40, 0xf9, 0x99, 0x27, 0x00, 0xf9, 0x87, 0x00, 0x80, 0x52, 0x87, 0x53, 0x00, 0xb9,
  0x08, 0x00, 0x80, 0x52, 0x88, 0x57, 0x00, 0xb9, 0xe1, 0x03, 0x1b, 0xaa, 0x81, 0x2f, 0x00, 0xf9,
  0x81, 0x33, 0x00, 0xf9, 0x0b, 0x00, 0x00, 0x90, 0x6b, 0x01, 0x40, 0xf9, 0xe0, 0x03, 0x1c, 0xaa,
  0x60, 0x01, 0x3f, 0xd6, 0xa0, 0x01, 0x00, 0xb4, 0x0d, 0x0c, 0x40, 0xf9, 0xbf, 0x01, 0x19, 0xeb,
  0x41, 0x01, 0x00, 0x54, 0x01, 0x00, 0x40, 0xb9, 0x02, 0x04, 0x40, 0xf9, 0x00, 0x08, 0x40, 0xf9,
  0x3f, 0x00, 0x00, 0x71, 0x20, 0x02, 0x00, 0x54, 0x3f, 0x04, 0x00, 0x71, 0x00, 0x01, 0x00, 0x54,
  0x3f, 0x08, 0x00, 0x71, 0xc0, 0x00, 0x00, 0x54, 0x60, 0x00, 0x80, 0xd2, 0xf8, 0x67, 0xc1, 0xa8,
  0xfb, 0x73, 0xc1, 0xa8, 0xfd, 0x7b, 0xc1, 0xa8, 0xc0, 0x03, 0x5f, 0xd6, 0x0a, 0x00, 0x80, 0xd2,
  0x8a, 0x53, 0x00, 0xf9, 0x20, 0x00, 0x80, 0xd2, 0xf8, 0x67, 0xc1, 0xa8, 0xfb, 0x73, 0xc1, 0xa8,
  0xfd, 0x7b, 0xc1, 0xa8, 0xc0, 0x03, 0x5f, 0xd6, 0x02, 0x14, 0x00, 0xf9, 0x0d, 0x7d, 0x80, 0xd2,
  0x0d, 0x0b, 0x0d, 0x9b, 0x8d, 0x53, 0x00, 0xf9, 0x00, 0x00, 0x80, 0xd2, 0xf8, 0x67, 0xc1, 0xa8,
  0xfb, 0x73, 0xc1, 0xa8, 0xfd, 0x7b, 0xc1, 0xa8, 0xc0, 0x03, 0x5f, 0xd6
]

def sysvCode : List UInt8 := [
  0x55, 0x48, 0x89, 0xe5, 0x48, 0x83, 0xec, 0x30, 0x48, 0x89, 0x1c, 0x24, 0x4c, 0x89, 0x64, 0x24,
  0x08, 0x4c, 0x89, 0x6c, 0x24, 0x10, 0x4c, 0x89, 0x74, 0x24, 0x18, 0x4c, 0x89, 0x7c, 0x24, 0x20,
  0x48, 0x8b, 0x4f, 0x30, 0x48, 0x8b, 0x49, 0x08, 0x48, 0x8b, 0x59, 0x20, 0x48, 0x8b, 0x51, 0x30,
  0x48, 0x8b, 0x49, 0x38, 0x48, 0x89, 0x5f, 0x48, 0xc7, 0x47, 0x50, 0x04, 0x00, 0x00, 0x00, 0xc7,
  0x47, 0x54, 0x00, 0x00, 0x00, 0x00, 0x48, 0x89, 0x77, 0x58, 0x48, 0x89, 0x77, 0x60, 0x49, 0x89,
  0xfe, 0x49, 0x89, 0xf7, 0x4c, 0x8b, 0x1d, 0x00, 0x00, 0x00, 0x00, 0x41, 0xff, 0xd3, 0x48, 0x85,
  0xc0, 0x0f, 0x84, 0xba, 0x00, 0x00, 0x00, 0x48, 0x8b, 0x48, 0x18, 0x48, 0x3b, 0xcb, 0x0f, 0x85,
  0xad, 0x00, 0x00, 0x00, 0x44, 0x8b, 0x00, 0x4c, 0x8b, 0x60, 0x08, 0x4c, 0x8b, 0x48, 0x10, 0x45,
  0x85, 0xc0, 0x0f, 0x84, 0x19, 0x00, 0x00, 0x00, 0x41, 0x83, 0xf8, 0x01, 0x0f, 0x84, 0xb5, 0x00,
  0x00, 0x00, 0x41, 0x83, 0xf8, 0x02, 0x0f, 0x84, 0xab, 0x00, 0x00, 0x00, 0xe9, 0x80, 0x00, 0x00,
  0x00, 0x4d, 0x89, 0x61, 0x20, 0x4d, 0x8b, 0x4e, 0x30, 0x4d, 0x8b, 0x49, 0x08, 0x4d, 0x8b, 0x29,
  0x4d, 0x8b, 0x51, 0x10, 0x4d, 0x8b, 0x49, 0x18, 0x4d, 0x89, 0x6e, 0x48, 0x41, 0xc7, 0x46, 0x50,
  0x04, 0x00, 0x00, 0x00, 0x41, 0xc7, 0x46, 0x54, 0x00, 0x00, 0x00, 0x00, 0x4c, 0x89, 0xfe, 0x49,
  0x89, 0x76, 0x58, 0x49, 0x89, 0x76, 0x60, 0x48, 0x8b, 0x05, 0x00, 0x00, 0x00, 0x00, 0x4c, 0x89,
  0xf7, 0xff, 0xd0, 0x48, 0x85, 0xc0, 0x0f, 0x84, 0x35, 0x00, 0x00, 0x00, 0x4c, 0x8b, 0x40, 0x18,
  0x4d, 0x3b, 0xc5, 0x0f, 0x85, 0x28, 0x00, 0x00, 0x00, 0x44, 0x8b, 0x18, 0x48, 0x8b, 0x70, 0x08,
  0x48, 0x8b, 0x78, 0x10, 0x45, 0x85, 0xdb, 0x0f, 0x84, 0x6b, 0x00, 0x00, 0x00, 0x41, 0x83, 0xfb,
  0x01, 0x0f, 0x84, 0x30, 0x00, 0x00, 0x00, 0x41, 0x83, 0xfb, 0x02, 0x0f, 0x84, 0x26, 0x00, 0x00,
  0x00, 0xb8, 0x03, 0x00, 0x00, 0x00, 0x48, 0x8b, 0x1c, 0x24, 0x4c, 0x8b, 0x64, 0x24, 0x08, 0x4c,
  0x8b, 0x6c, 0x24, 0x10, 0x4c, 0x8b, 0x74, 0x24, 0x18, 0x4c, 0x8b, 0x7c, 0x24, 0x20, 0x48, 0x83,
  0xc4, 0x30, 0x48, 0x89, 0xec, 0x5d, 0xc3, 0x49, 0xc7, 0x86, 0xa0, 0x00, 0x00, 0x00, 0x00, 0x00,
  0x00, 0x00, 0xb8, 0x01, 0x00, 0x00, 0x00, 0x48, 0x8b, 0x1c, 0x24, 0x4c, 0x8b, 0x64, 0x24, 0x08,
  0x4c, 0x8b, 0x6c, 0x24, 0x10, 0x4c, 0x8b, 0x74, 0x24, 0x18, 0x4c, 0x8b, 0x7c, 0x24, 0x20, 0x48,
  0x83, 0xc4, 0x30, 0x48, 0x89, 0xec, 0x5d, 0xc3, 0x48, 0x89, 0x77, 0x28, 0x49, 0x69, 0xcc, 0xe8,
  0x03, 0x00, 0x00, 0x48, 0x03, 0xce, 0x49, 0x89, 0x8e, 0xa0, 0x00, 0x00, 0x00, 0x48, 0x33, 0xc0,
  0x48, 0x8b, 0x1c, 0x24, 0x4c, 0x8b, 0x64, 0x24, 0x08, 0x4c, 0x8b, 0x6c, 0x24, 0x10, 0x4c, 0x8b,
  0x74, 0x24, 0x18, 0x4c, 0x8b, 0x7c, 0x24, 0x20, 0x48, 0x83, 0xc4, 0x30, 0x48, 0x89, 0xec, 0x5d,
  0xc3
]

def windowsCode : List UInt8 := [
  0x55, 0x48, 0x89, 0xe5, 0x48, 0x83, 0xec, 0x40, 0x48, 0x89, 0x74, 0x24, 0x20, 0x48, 0x89, 0x7c,
  0x24, 0x28, 0x4c, 0x89, 0x64, 0x24, 0x30, 0x4c, 0x89, 0x74, 0x24, 0x38, 0x4c, 0x8b, 0x41, 0x30,
  0x4d, 0x8b, 0x40, 0x08, 0x49, 0x8b, 0x78, 0x20, 0x4d, 0x8b, 0x48, 0x30, 0x4d, 0x8b, 0x40, 0x38,
  0x48, 0x89, 0x79, 0x48, 0xc7, 0x41, 0x50, 0x04, 0x00, 0x00, 0x00, 0xc7, 0x41, 0x54, 0x00, 0x00,
  0x00, 0x00, 0x48, 0x89, 0x51, 0x58, 0x48, 0x89, 0x51, 0x60, 0x49, 0x89, 0xd6, 0x4c, 0x8b, 0x1d,
  0x00, 0x00, 0x00, 0x00, 0x48, 0x89, 0xce, 0x41, 0xff, 0xd3, 0x48, 0x85, 0xc0, 0x0f, 0x84, 0xb8,
  0x00, 0x00, 0x00, 0x48, 0x8b, 0x48, 0x18, 0x48, 0x3b, 0xcf, 0x0f, 0x85, 0xab, 0x00, 0x00, 0x00,
  0x44, 0x8b, 0x00, 0x48, 0x8b, 0x78, 0x08, 0x4c, 0x8b, 0x48, 0x10, 0x45, 0x85, 0xc0, 0x0f, 0x84,
  0x19, 0x00, 0x00, 0x00, 0x41, 0x83, 0xf8, 0x01, 0x0f, 0x84, 0xaf, 0x00, 0x00, 0x00, 0x41, 0x83,
  0xf8, 0x02, 0x0f, 0x84, 0xa5, 0x00, 0x00, 0x00, 0xe9, 0x7e, 0x00, 0x00, 0x00, 0x49, 0x89, 0x79,
  0x20, 0x4c, 0x8b, 0x4e, 0x30, 0x4d, 0x8b, 0x49, 0x08, 0x4d, 0x8b, 0x21, 0x4d, 0x8b, 0x51, 0x10,
  0x4d, 0x8b, 0x49, 0x18, 0x4c, 0x89, 0x66, 0x48, 0xc7, 0x46, 0x50, 0x04, 0x00, 0x00, 0x00, 0xc7,
  0x46, 0x54, 0x00, 0x00, 0x00, 0x00, 0x4c, 0x89, 0xf2, 0x48, 0x89, 0x56, 0x58, 0x48, 0x89, 0x56,
  0x60, 0x48, 0x8b, 0x05, 0x00, 0x00, 0x00, 0x00, 0x48, 0x89, 0xf1, 0xff, 0xd0, 0x48, 0x85, 0xc0,
  0x0f, 0x84, 0x35, 0x00, 0x00, 0x00, 0x4c, 0x8b, 0x40, 0x18, 0x4d, 0x3b, 0xc4, 0x0f, 0x85, 0x28,
  0x00, 0x00, 0x00, 0x44, 0x8b, 0x18, 0x48, 0x8b, 0x48, 0x08, 0x48, 0x8b, 0x40, 0x10, 0x45, 0x85,
  0xdb, 0x0f, 0x84, 0x63, 0x00, 0x00, 0x00, 0x41, 0x83, 0xfb, 0x01, 0x0f, 0x84, 0x2c, 0x00, 0x00,
  0x00, 0x41, 0x83, 0xfb, 0x02, 0x0f, 0x84, 0x22, 0x00, 0x00, 0x00, 0xb8, 0x03, 0x00, 0x00, 0x00,
  0x48, 0x8b, 0x74, 0x24, 0x20, 0x48, 0x8b, 0x7c, 0x24, 0x28, 0x4c, 0x8b, 0x64, 0x24, 0x30, 0x4c,
  0x8b, 0x74, 0x24, 0x38, 0x48, 0x83, 0xc4, 0x40, 0x48, 0x89, 0xec, 0x5d, 0xc3, 0x48, 0xc7, 0x86,
  0xa0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xb8, 0x01, 0x00, 0x00, 0x00, 0x48, 0x8b, 0x74,
  0x24, 0x20, 0x48, 0x8b, 0x7c, 0x24, 0x28, 0x4c, 0x8b, 0x64, 0x24, 0x30, 0x4c, 0x8b, 0x74, 0x24,
  0x38, 0x48, 0x83, 0xc4, 0x40, 0x48, 0x89, 0xec, 0x5d, 0xc3, 0x48, 0x89, 0x48, 0x28, 0x48, 0x69,
  0xd7, 0xe8, 0x03, 0x00, 0x00, 0x48, 0x03, 0xca, 0x48, 0x89, 0x8e, 0xa0, 0x00, 0x00, 0x00, 0x48,
  0x33, 0xc0, 0x48, 0x8b, 0x74, 0x24, 0x20, 0x48, 0x8b, 0x7c, 0x24, 0x28, 0x4c, 0x8b, 0x64, 0x24,
  0x30, 0x4c, 0x8b, 0x74, 0x24, 0x38, 0x48, 0x83, 0xc4, 0x40, 0x48, 0x89, 0xec, 0x5d, 0xc3
]


open Vesper.HandlerEvidence

inductive Target where
  | arm | sysv | windows
  deriving BEq

def symbol : Target → List UInt8
  | .arm => armCode
  | .sysv => sysvCode
  | .windows => windowsCode

-- Architectural register numbers, not positions within a spill image.
abbrev Reg := Nat
def rax := 0
def rcx := 1
def rdx := 2
def rbx := 3
def rsi := 6
def rdi := 7
def r8 := 8
def r9 := 9
def r10 := 10
def r11 := 11
def r12 := 12
def r13 := 13
def r14 := 14
def r15 := 15

structure Convention where
  ctx : Reg
  arg : Reg
  savedCtx : Reg
  savedArg : Reg
  ret : Reg

def abi : Target → Convention
  | .arm => ⟨0, 1, 28, 27, 0⟩
  | .sysv => ⟨rdi, rsi, r14, r15, rax⟩
  | .windows => ⟨rcx, rdx, rsi, r14, rax⟩

-- Register operands at each call and its resume point. In particular,
-- the register loaded from the slot need not be live after the echo check.
structure SiteRegs where
  vector : Reg
  handler : Reg
  evidence : Reg
  callee : Reg
  echo : Reg
  kind : Reg
  value : Reg
  data : Reg

inductive Park where
  | inner | outer
  deriving BEq

def site : Target → Park → SiteRegs
  | .arm, .inner => ⟨2, 3, 24, 7, 9, 12, 24, 13⟩
  | .arm, .outer => ⟨6, 7, 25, 11, 13, 1, 2, 0⟩
  | .sysv, .inner => ⟨rcx, rdx, rbx, r11, rcx, r8, r12, r9⟩
  | .sysv, .outer => ⟨r9, r10, r13, rax, r8, r11, rsi, rdi⟩
  | .windows, .inner => ⟨r8, r9, rdi, r11, rcx, r8, rdi, r9⟩
  | .windows, .outer => ⟨r9, r10, r12, rax, r8, r11, rcx, rax⟩

def contextEvidence := 48
def headerSlots := 8
def slotHandler := 16
def contextRequest := 72
def requestOp := 80
def requestFlags := 84
def requestArg0 := 88
def requestArg1 := 96
def ask := 4
def replyEcho := 24
def replyValue := 8
def replyData := 16
def firstData := 32
def secondData := 40
def resultOffset := 160
def returnValue := 0
def returnError := 1
def returnCancel := 2
def badSignal := 3

inductive Op where
  | load (dst base : Reg) (off : Nat)
  | store (base : Reg) (off : Nat) (src : Reg)
  | setField (base : Reg) (off imm : Nat) (tmp : Reg)
  | copy (dst src : Reg)
  | got (dst : Reg)

def before (t : Target) (p : Park) : List Op :=
  let a := abi t
  let r := site t p
  let first := site t .inner
  let base := if p == .inner then a.ctx else a.savedCtx
  let slot := if p == .inner then slotSize else 0
  let prepare : List Op := if p == .inner then [] else [.store first.data firstData first.value]
  let restoreArg : List Op := if p == .inner then [] else [.copy a.arg a.savedArg]
  let save : List Op := if p == .outer then [.got r.callee, .copy a.ctx a.savedCtx]
    else if t == .sysv then [.copy a.savedCtx a.ctx, .copy a.savedArg a.arg, .got r.callee]
    else [.copy a.savedArg a.arg, .got r.callee, .copy a.savedCtx a.ctx]
  prepare ++ [
    .load r.vector base contextEvidence, .load r.vector r.vector headerSlots,
    .load r.evidence r.vector slot, .load r.handler r.vector (slot + slotHandler),
    .load r.vector r.vector (slot + stateOffset), .store base contextRequest r.evidence,
    .setField base requestOp ask r.handler, .setField base requestFlags 0 (r.handler + 1)] ++
    restoreArg ++ [.store base requestArg0 a.arg, .store base requestArg1 a.arg] ++ save

namespace Encode

abbrev Bytes := List UInt8
def byteBits := 8
def little (n : Nat) : Bytes :=
  [n.toUInt8, (n >>> byteBits).toUInt8, (n >>> (2 * byteBits)).toUInt8,
    (n >>> (3 * byteBits)).toUInt8]

def regBank := 8
def rexTag := 0x40
def rexW := 8
def rexR := 4
def modRegister := 0xc0
def modDisp8 := 0x40
def modDisp32 := 0x80
def maxDisp8 := 127
def rex (wide : Bool) (reg base : Reg) : Bytes :=
  let bits := (if wide then rexW else 0) + rexR * (reg / regBank) + base / regBank
  if bits == 0 then [] else [(rexTag + bits).toUInt8]

def modRM (mode reg base : Nat) : UInt8 :=
  (mode + reg % regBank * regBank + base % regBank).toUInt8

def rr (op : UInt8) (reg base : Reg) (wide := true) : Bytes :=
  rex wide reg base ++ [op, modRM modRegister reg base]

def mem (op : UInt8) (reg base off : Nat) (wide := true) : Bytes :=
  let mode := if off == 0 then 0 else if off ≤ maxDisp8 then modDisp8 else modDisp32
  let disp := if off == 0 then [] else if off ≤ maxDisp8 then [off.toUInt8] else little off
  rex wide reg base ++ [op, modRM mode reg base] ++ disp

def movLoad : UInt8 := 0x8b
def movStore : UInt8 := 0x89
def movImmediate : UInt8 := 0xc7
def ripRelative := 5
def armRn := 32
def armRm := 65536
def armDisp := 1024
def armWord := 4
def armLdr := 0xf9400000
def armStr := 0xf9000000
def armLdrW := 0xb9400000
def armStrW := 0xb9000000
def armMovW := 0x52800000
def armMovX := 0xd2800000
def armCopy := 0xaa0003e0
def armAdrp := 0x90000000
def indexed (op reg base off : Nat) (width := wordSize) :=
  little (op + reg + armRn * base + armDisp * (off / width))

def armOp : Op → Bytes
  | .load dst base off => indexed armLdr dst base off
  | .store base off src => indexed armStr src base off
  | .setField base off imm tmp =>
    little (armMovW + tmp + armRn * imm) ++ indexed armStrW tmp base off armWord
  | .copy dst src => little (armCopy + dst + armRm * src)
  | .got dst => little (armAdrp + dst) ++ indexed armLdr dst dst 0

def x86Op : Op → Bytes
  | .load dst base off => mem movLoad dst base off
  | .store base off src => mem movStore src base off
  | .setField base off imm _ => mem movImmediate 0 base off false ++ little imm
  | .copy dst src => rr movStore src dst
  | .got dst => rex true dst ripRelative ++ [movLoad, modRM 0 dst ripRelative] ++ little 0

-- Frame setup and teardown delimit the evidence-live interval.
def enter : Target → Bytes
  | .arm => little 0xa9bf7bfd ++ little 0x910003fd ++ little 0xa9bf73fb ++ little 0xa9bf67f8
  | .sysv => [0x55,0x48,0x89,0xe5,0x48,0x83,0xec,0x30,
      0x48,0x89,0x1c,0x24,0x4c,0x89,0x64,0x24,8,0x4c,0x89,0x6c,0x24,16,
      0x4c,0x89,0x74,0x24,24,0x4c,0x89,0x7c,0x24,32]
  | .windows => [0x55,0x48,0x89,0xe5,0x48,0x83,0xec,0x40,
      0x48,0x89,0x74,0x24,32,0x48,0x89,0x7c,0x24,40,
      0x4c,0x89,0x64,0x24,48,0x4c,0x89,0x74,0x24,56]

def leave : Target → Bytes
  | .arm => little 0xa8c167f8 ++ little 0xa8c173fb ++ little 0xa8c17bfd ++ little 0xd65f03c0
  | .sysv => [0x48,0x8b,0x1c,0x24,0x4c,0x8b,0x64,0x24,8,0x4c,0x8b,0x6c,0x24,16,
      0x4c,0x8b,0x74,0x24,24,0x4c,0x8b,0x7c,0x24,32,
      0x48,0x83,0xc4,0x30,0x48,0x89,0xec,0x5d,0xc3]
  | .windows => [0x48,0x8b,0x74,0x24,32,0x48,0x8b,0x7c,0x24,40,
      0x4c,0x8b,0x64,0x24,48,0x4c,0x8b,0x74,0x24,56,
      0x48,0x83,0xc4,0x40,0x48,0x89,0xec,0x5d,0xc3]

def entry (t : Target) (p : Park) : Bytes :=
  let r := site t p
  if t == .arm then (before t p).flatMap armOp ++ little (0xd63f0000 + armRn * r.callee)
  else (before t p).flatMap x86Op ++ rr 0xff 2 r.callee false

def violation (t : Target) :=
  (if t == .arm then little (armMovX + armRn * badSignal)
   else [0xb8] ++ little badSignal) ++ leave t

def stop (t : Target) :=
  let ctx := (abi t).savedCtx
  (if t == .arm then little (armMovX + r10) ++ indexed armStr r10 ctx resultOffset ++
    little (armMovX + armRn * returnError)
   else mem movImmediate 0 ctx resultOffset ++ little 0 ++ [0xb8] ++ little returnError) ++ leave t

def scale := 1000
def complete (t : Target) :=
  let first := (site t .inner).value
  let last := site t .outer
  let ctx := (abi t).savedCtx
  (if t == .arm then
     indexed armStr last.value last.data secondData ++ little (armMovX + r13 + armRn * scale) ++
     little (0x9b000000 + r13 + armRn * first + armDisp * last.value + armRm * r13) ++
     indexed armStr r13 ctx resultOffset ++ little armMovX
   else
     let tmp := if t == .sysv then rcx else rdx
     let sum := rcx
     mem movStore last.value last.data secondData ++ rr 0x69 tmp first ++ little scale ++
     rr 0x03 sum (if t == .sysv then last.value else tmp) ++
     mem movStore sum ctx resultOffset ++ rr 0x33 rax rax) ++ leave t

-- Distances count bytes from the end of each branch. AAPCS64 branches
-- instead count instruction words from the start of the branch.
def armEq := 0x54000000
def armNe := 0x54000001
def armZero := 0xb4000000
def armCmpW := 0x7100001f
def armCmp := 0xeb00001f
def x86Eq : UInt8 := 0x84
def x86Ne : UInt8 := 0x85
def x86Test : UInt8 := 0x85
def armBranch (opcode bytes : Nat) := little (opcode + armRn * (bytes / armWord + 1))
def x86Branch (opcode : UInt8) (bytes : Nat) : Bytes := [0x0f, opcode] ++ little bytes

def gate (t : Target) (p : Park) (between : Nat) : Bytes :=
  let r := site t p
  let ret := (abi t).ret
  let arm := t == .arm
  let other := if p == .outer then [] else
    if arm then little (0x14000000 + between / armWord + 1) else [0xe9] ++ little between
  let bad := other.length + between
  let failed := bad + (violation t).length
  let accepted := if p == .inner then other.length else failed + (stop t).length
  let branch := fun (kind skip : Nat) =>
    if arm then little (armCmpW + armRn * r.kind + armDisp * kind) ++ armBranch armEq skip
    else
      let test := if kind == 0 then rr x86Test r.kind r.kind false
                  else rr 0x83 7 r.kind false ++ [kind.toUInt8]
      test ++ x86Branch x86Eq skip
  let cancel := branch returnCancel failed
  let error := branch returnError (cancel.length + failed)
  let success := branch returnValue (error.length + cancel.length + accepted)
  let values := if arm then
      indexed armLdrW r.kind ret 0 armWord ++ indexed armLdr r.value ret replyValue ++
      indexed armLdr r.data ret replyData
    else mem movLoad r.kind ret 0 false ++ mem movLoad r.value ret replyValue ++
      mem movLoad r.data ret replyData
  let afterEcho := values ++ success ++ error ++ cancel
  let skip := afterEcho.length + bad
  let echo := if arm then
      indexed armLdr r.echo ret replyEcho ++ little (armCmp + armRn * r.echo + armRm * r.evidence) ++
      armBranch armNe skip
    else mem movLoad r.echo ret replyEcho ++ rr 0x3b r.echo r.evidence ++ x86Branch x86Ne skip
  let nonnull := if arm then armBranch (armZero + ret) (echo.length + skip)
    else rr x86Test ret ret ++ x86Branch x86Eq (echo.length + skip)
  nonnull ++ echo ++ afterEcho ++ other

def function (t : Target) : Bytes :=
  let second := entry t .outer ++ gate t .outer 0
  enter t ++ entry t .inner ++ gate t .inner second.length ++ second ++
    violation t ++ stop t ++ complete t

end Encode

allocation_recursion_budget
allocation_reduction_budget
theorem encoded (t : Target) : symbol t = Encode.function t := by
  cases t <;> rfl

/- Project execution to the live evidence, arguments and reply checks.
   The imported park is an ABI boundary. Only callee-saved registers and
   the immutable evidence vector survive. Neither the allocator nor the
   reply gate can inspect the freshly chosen identities as static tags. -/
structure Installation where
  identity : UInt64
  handler : UInt64
  state : UInt64

structure Inputs where
  outer : Installation
  inner : Installation
  arg : UInt64

structure Reply where
  present : Bool
  echo : UInt64
  kind : UInt32
  value : UInt64

inductive Value where
  | ctx | vector | slots | data | park | unknown
  | bits (v : UInt64)

structure Machine where
  regs : Reg → Value
  fields : Nat → Value
  answer : Value := .unknown
  fault : Bool := false

def start (t : Target) (i : Inputs) : Machine where
  regs := fun reg =>
    if reg == (abi t).ctx then .ctx else if reg == (abi t).arg then .bits i.arg else .unknown
  fields := fun _ => .unknown

def Machine.put (m : Machine) (d : Reg) (v : Value) : Machine :=
  {m with regs := fun r => if r == d then v else m.regs r}

def Machine.store (m : Machine) (base : Reg) (off : Nat) (v : Value) : Machine :=
  match m.regs base with
  | .ctx => {m with fields := fun n => if n == off then v else m.fields n}
  | .data => if off == firstData then {m with answer := v} else {m with fault := true}
  | _ => {m with fault := true}

def Machine.read (m : Machine) (i : Inputs) (base : Reg) (off : Nat) : Value :=
  match m.regs base with
  | .ctx => if off == contextEvidence then .vector else m.fields off
  | .vector => if off == headerSlots then .slots else .unknown
  | .slots =>
    let slot := if off < slotSize then i.outer else i.inner
    if off ≥ 2 * slotSize then .unknown
    else if off % slotSize == 0 then .bits slot.identity
    else if off % slotSize == slotHandler then .bits slot.handler
    else if off % slotSize == stateOffset then .bits slot.state
    else .unknown
  | _ => .unknown

def Machine.step (t : Target) (i : Inputs) (m : Machine) : Op → Machine
  | .load d b off =>
    match m.read i b off with
    | .unknown => {m with fault := true}
    | v => m.put d v
  | .store b off s => m.store b off (m.regs s)
  | .setField b off imm tmp =>
    let v := Value.bits imm.toUInt64
    let next := if t == .arm then m.put tmp v else m
    next.store b off v
  | .copy d s => m.put d (m.regs s)
  | .got d => m.put d .park

def issue (t : Target) (i : Inputs) (p : Park) (m : Machine) : Machine :=
  (before t p).foldl (fun current op =>
    Machine.casesOn (motive := fun _ => Machine) current fun regs fields answer fault =>
      Machine.step t i ⟨regs, fields, answer, fault⟩ op) m

def rbp := 5

def saved : Target → List Reg
  | .arm => [19,20,21,22,23,24,25,26,27,28,29]
  | .sysv => [r15,r14,r13,r12,rbx,rbp]
  | .windows => [r15,r14,r13,r12,rsi,rdi,rbx,rbp]

def afterCall (t : Target) (m : Machine) : Machine :=
  {m with regs := fun r => if (saved t).contains r then m.regs r else .unknown}

structure Request where
  callee : Value
  context : Value
  identity : Value
  op : Value
  flags : Value
  arg0 : Value
  arg1 : Value
  live : Value
  firstAnswer : Value
  fault : Bool

def observe (t : Target) (p : Park) (m : Machine) : Request :=
  let regs := site t p
  ⟨m.regs regs.callee, m.regs (abi t).ctx, m.fields contextRequest,
    m.fields requestOp, m.fields requestFlags, m.fields requestArg0, m.fields requestArg1,
    (afterCall t m).regs regs.evidence, m.answer, m.fault⟩

def request (identity arg : UInt64) (previous : Value) : Request :=
  ⟨.park, .ctx, .bits identity, .bits ask.toUInt64, .bits 0, .bits arg, .bits arg,
    .bits identity, previous, false⟩

inductive Result where
  | violation | stopped
  | complete (first second : Value)

inductive Trace where
  | exit (result : Result)
  | park (req : Request) (rest : Trace)

def unpack (r : SiteRegs) (echoed : Machine) (reply : Reply) : Machine :=
  ((echoed.put r.kind (.bits reply.kind.toUInt64)).put r.value
    (.bits reply.value)).put r.data .data

def gate {α : Type} (t : Target) (p : Park) (m : Machine) (reply : Reply)
    (exit : Result → α) (next : Machine → α) : α :=
  if !reply.present then exit .violation else
  let r := site t p
  let back := afterCall t m
  let echoed := back.put r.echo (.bits reply.echo)
  match echoed.regs r.echo, echoed.regs r.evidence with
  | .bits actual, .bits live =>
    if actual != live then exit .violation else
    let loaded := unpack r echoed reply
    match loaded.regs r.kind with
    | .bits k =>
      if k == returnValue.toUInt64 then next loaded
      else if k == returnError.toUInt64 || k == returnCancel.toUInt64 then exit .stopped
      else exit .violation
    | _ => exit .violation
  | _, _ => exit .violation

def run (bytes : List UInt8) (t : Target) (i : Inputs) (one two : Reply) : Option Trace :=
  if bytes == Encode.function t then
    let first := issue t i .inner (start t i)
    some (.park (observe t .inner first) (gate t .inner first one .exit fun received =>
      let second := issue t i .outer received
      .park (observe t .outer second) (gate t .outer second two .exit fun done =>
        .exit (.complete (done.regs (site t .inner).value) (done.regs (site t .outer).value)))))
  else none

def resume (id : UInt64) (reply : Reply) (next : Trace) : Trace :=
  if !reply.present then .exit .violation
  else if reply.echo != id then .exit .violation
  else if reply.kind.toUInt64 == returnValue.toUInt64 then next
  else if reply.kind.toUInt64 == returnError.toUInt64 ||
          reply.kind.toUInt64 == returnCancel.toUInt64 then .exit .stopped
  else .exit .violation

def expected (i : Inputs) (one two : Reply) : Trace :=
  .park (request i.inner.identity i.arg .unknown) (resume i.inner.identity one
    (.park (request i.outer.identity i.arg (.bits one.value)) (resume i.outer.identity two
      (.exit (.complete (.bits one.value) (.bits two.value))))))

allocation_recursion_budget
allocation_reduction_budget
theorem nested_calls (t : Target) (i : Inputs) (one two : Reply) :
    run (symbol t) t i one two = some (expected i one two) := by
  unfold run
  rw [encoded, beq_self_eq_true, ite_eq_left rfl]
  cases t <;> rfl

-- Observe the machine at the call instruction, taking the second park
-- only through the first gate with a successful first answer.
def accepted (i : Inputs) (value : UInt64) : Reply :=
  ⟨true, i.inner.identity, returnValue.toUInt32, value⟩

def capture (bytes : List UInt8) (t : Target) (i : Inputs) (value : UInt64)
    (p : Park) : Option Machine :=
  if bytes == Encode.function t then
    let first := issue t i .inner (start t i)
    match p with
    | .inner => some first
    | .outer => gate t .inner first (accepted i value) (fun _ => none)
        (fun m => some (issue t i .outer m))
  else none

def point (t : Target) (i : Inputs) (value : UInt64) (p : Park) : Machine :=
  let first := issue t i .inner (start t i)
  match p with
  | .inner => first
  | .outer =>
    let r := site t .inner
    let echoed := (afterCall t first).put r.echo (.bits i.inner.identity)
    issue t i .outer (unpack r echoed (accepted i value))

allocation_recursion_budget
theorem captured (t : Target) (i : Inputs) (value : UInt64) (p : Park) :
    capture (symbol t) t i value p = some (point t i value p) := by
  unfold capture
  rw [encoded, beq_self_eq_true, ite_eq_left rfl]
  cases p with
  | inner => rfl
  | outer =>
    let check := fun (target : Target) =>
      (if i.inner.identity != i.inner.identity then none else some (point target i value .outer))
    have reduced : gate t .inner (issue t i .inner (start t i)) (accepted i value)
        (fun _ => none) (fun m => some (issue t i .outer m)) = check t := by
      cases t <;> rfl
    exact reduced.trans (by simp [check])

def actual (m : Machine) (reg : Reg) (old : UInt64) : UInt64 :=
  match m.regs reg with
  | .bits x => x
  | _ => old

def identity (i : Inputs) : Park → UInt64
  | .inner => i.inner.identity
  | .outer => i.outer.identity

def index (t : Target) (p : Park) := (saved t).idxOf (site t p).evidence

namespace Arm

open FiberSwitch

-- Inject live integer operands into an otherwise arbitrary switch state.
-- Pointers, the scheduler's arguments and unrelated registers stay abstract.
def inject (m : NestedAllocation.Machine) (s : CPU) : CPU :=
  {s with x := fun r => if (saved .arm).contains r then actual m r (s.x r) else s.x r}

allocation_recursion_budget
theorem saved_identity (i : Inputs) (value : UInt64) (p : Park) (s : CPU)
    (valid : Valid s) (top : Nat) :
    ∃ m out, capture armCode .arm i value p = some m ∧
      execute switch_code (inject m s) = some out ∧
      EvidenceUnwind.Arm.parked (inject m s) out top (.reg (index .arm p)) =
        some (identity i p) := by
  let m := point .arm i value p
  have ok : Valid (inject m s) :=
    ⟨valid.room, valid.topAligned, valid.nextAligned, valid.cellAligned, valid.nextFits,
      valid.cellFits, valid.stacks, valid.cellOld, valid.cellNext⟩
  obtain ⟨out, ran, eq⟩ := EvidenceUnwind.Arm.image _ ok top
  refine ⟨m, out, captured .arm i value p, ran, ?_⟩
  rw [eq]
  cases p <;> rfl

end Arm

namespace SysV

def inject (m : Machine) (s : FiberSwitchX86.Machine) : FiberSwitchX86.Machine :=
  let regs := s.saved
  {s with saved := {regs with
    rbx := actual m rbx regs.rbx, r12 := actual m r12 regs.r12,
    r13 := actual m r13 regs.r13, r14 := actual m r14 regs.r14, r15 := actual m r15 regs.r15}}

allocation_recursion_budget
theorem saved_identity (i : Inputs) (value : UInt64) (p : Park)
    (host : FiberSwitchX86.Platform) (s : FiberSwitchX86.Machine) (base : Nat)
    (valid : FiberSwitchX86.Valid host s base) (top : Nat) :
    ∃ m out, capture sysvCode .sysv i value p = some m ∧
      FiberSwitchX86.execute switch_x86_code (inject m s) = some out ∧
      EvidenceUnwind.SysV.parked (inject m s) out top (.reg (index .sysv p)) =
        some (identity i p) := by
  let m := point .sysv i value p
  have ok : FiberSwitchX86.Valid host (inject m s) base := by
    cases valid
    constructor <;> assumption
  obtain ⟨out, ran, eq⟩ := EvidenceUnwind.SysV.image _ _ _ ok top
  refine ⟨m, out, captured .sysv i value p, ran, ?_⟩
  rw [eq]
  cases p <;> rfl

end SysV

-- The second operation is forwarded explicitly to the outer installation.
-- Resolve both sites in the same lexical environment, even when the caller
-- supplied additional slots beyond the two required by this entry.
def source (env : List Slot) (inner outer : Query) (arg : UInt64)
    (one two : Reply) : Option Trace := do
  let first ← dispatch inner env
  let second ← dispatch outer env
  let a := UInt64.ofNat first.identity
  let b := UInt64.ofNat second.identity
  return .park (request a arg .unknown) (resume a one
    (.park (request b arg (.bits one.value)) (resume b two
      (.exit (.complete (.bits one.value) (.bits two.value))))))

theorem lexical_nested (t : Target) (env : List Slot) (inner outer : Query)
    (inside outside : Slot) (i : Inputs) (one two : Reply)
    (unqualified : depth inner (env.map Slot.site) = some 1)
    (forwarded : depth outer (env.map Slot.site) = some 0)
    (innerSlot : env.reverse[1]? = some inside) (outerSlot : env.reverse[0]? = some outside)
    (innerId : i.inner.identity.toNat = inside.identity)
    (outerId : i.outer.identity.toNat = outside.identity) :
    run (symbol t) t i one two = source env inner outer i.arg one two := by
  rw [nested_calls, source, ← lexical_load, ← lexical_load, unqualified, forwarded]
  simp only [load, innerSlot, outerSlot, bind, Option.bind,
    ← innerId, ← outerId, UInt64.ofNat_toNat]
  rfl

end VesperProofs.NestedAllocation
