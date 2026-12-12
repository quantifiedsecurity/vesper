import CodegenFrameImage
open Vesper.VerifiedCodegen Vesper.CodegenCallEncoding Vesper.CodegenCallEncoding.FrameBytes
open Vesper.CodegenCallEncoding.FrameImage

private def rows : List Lir :=
  [.label 4,
   .enter 8,
   .label 5,
   .call 6,
   .loadOut 5 0,
   .const 3 0,
   .compare .eq .u64 4 5 3,
   .branchZero 4 17,
   .loadOut 6 1,
   .jump 18,
   .label 17,
   .const 3 1,
   .compare .eq .u64 4 5 3,
   .branchZero 4 19,
   .jump 15,
   .label 19,
   .trap .unreachable,
   .label 18,
   .storeOut 1 6,
   .call 8,
   .loadOut 2 0,
   .jump 16,
   .label 15,
   .call 10,
   .loadOut 2 0,
   .label 16,
   .storeIn 0 2,
   .ret,
   .label 6,
   .enter 8,
   .scope 21 1,
   .label 7,
   .const 4 255,
   .const 5 1,
   .storeOut 2 4,
   .storeOut 3 5,
   .call 12,
   .loadOut 5 0,
   .const 4 0,
   .compare .eq .u64 6 5 4,
   .branchZero 6 22,
   .loadOut 6 1,
   .jump 23,
   .label 22,
   .storeIn 0 5,
   .ret,
   .label 23,
   .const 5 0,
   .storeIn 0 5,
   .storeIn 1 6,
   .ret,
   .label 21,
   .const 6 1,
   .storeIn 0 6,
   .ret,
   .scope 0 1,
   .trap .unreachable,
   .label 8,
   .enter 2,
   .label 9,
   .loadIn 1 1,
   .move 0 1,
   .storeIn 0 0,
   .ret,
   .label 10,
   .enter 2,
   .label 11,
   .const 0 42,
   .storeIn 0 0,
   .ret,
   .label 12,
   .enter 4,
   .scope 27 1,
   .label 13,
   .loadIn 0 2,
   .loadIn 1 3,
   .move 2 0,
   .move 0 1,
   .arith .add .u8 1 2 0,
   .const 0 0,
   .storeIn 0 0,
   .storeIn 1 1,
   .ret,
   .label 27,
   .const 1 1,
   .storeIn 0 1,
   .ret,
   .scope 0 1,
   .trap .unreachable]

private def labels (label : Nat) : Option Nat :=
  ((rows.zipIdx).find? (fun item => match item.1 with
    | .label id => id == label
    | _ => false)).map Prod.snd

private def owner (pc : Nat) : Option Nat :=
  ((rows.zipIdx.take (pc + 1)).reverse.find? fun (row, index) =>
    match row, rows[index + 1]? with
    | .label _, some (.enter _) => true
    | _, _ => false).map Prod.snd

private def elfCode : Nat := 0x80
private def armMainCall : Nat := 4
private def xMainCall : Nat := 7
private def exitStubBytes : Nat := 12
private def exitCount : Nat := 4

private def riscvCallHi : Nat := 4
private def riscvCallLo : Nat := 8
private def riscvPageSize : Int := 4096

private def bodyOffset (target : Target) (text : List Nat) : Option Nat := do
  match target with
  | .arm =>
    let word ← Rv64.Sem.readWordLE (text.drop armMainCall)
    let (dest, _) ← runA64Call word armMainCall
    return dest.toNat
  | .x86 _ =>
    let bytes := (text.drop xMainCall).take (X64.Br.size .call)
    let (dest, _, _) ← runX64Call bytes xMainCall 0 (fun _ => 0)
    return dest.toNat

private def checkFile (file : String) (target : Target) : IO Unit := do
  let text := (← IO.FS.readBinFile file).data.toList.map UInt8.toNat |>.drop elfCode
  let some start := bodyOffset target text | throw (IO.userError "entry call does not decode")
  let body := text.drop start
  let fallback := fun (label : Nat) => ((label : Int) - exitCount) * exitStubBytes
  unless check target rows labels owner fallback body do
    let miss := rows.zipIdx.find? fun (row, pc) => !checkRow target rows labels owner fallback body pc row
    let index := (miss.map Prod.snd).getD rows.length
    let actual := fetch target rows body index
    throw (IO.userError s!"first rejected row {index}, byte offset {target.address 0 rows index}, physical {body.length}, expected {target.address 0 rows rows.length}, bytes {repr actual}")
  let mut mutations := 0
  for (row, pc) in rows.zipIdx do
    let bytes := fetch target rows body pc
    if bytes.isEmpty then continue
    let pos := (target.address 0 rows (pc + 1)).toNat - 1
    let mutated := body.set pos ((body[pos]?.getD 0) ^^^ 1)
    if checkRow target rows labels owner fallback mutated pc row then
      throw (IO.userError s!"accepted a mutation at row {pc}")
    mutations := mutations + 1
  IO.println s!"{file}: accepted {rows.length} rows, {body.length} body bytes, rejected {mutations} changed rows"

private def checkRiscv (file : String) : IO Unit := do
  let text := (← IO.FS.readBinFile file).data.toList.map UInt8.toNat |>.drop elfCode
  let some (.auipc ra hi) := Rv64.Sem.fetchBytes text riscvCallHi
    | throw (IO.userError "expected AUIPC in the startup call")
  let some (.jalr dst src lo) := Rv64.Sem.fetchBytes text riscvCallLo
    | throw (IO.userError "expected JALR in the startup call")
  unless ra == Rv64.ra && dst == ra && src == ra do
    throw (IO.userError "unexpected startup registers")
  let entry : Int := riscvCallHi + hi * riscvPageSize + lo
  let body := text.drop entry.toNat
  let fallback := fun (label : Nat) => ((label : Int) - exitCount) * exitStubBytes
  unless checkRv64CompactedScopedImage rows labels fallback body do
    throw (IO.userError "RV64 image rejected")
  let mut mutations := 0
  for pc in [0:rows.length] do
    let start := rv64ChunkOffset (compactSelectedRows rows) pc
    let stop := rv64ChunkOffset (compactSelectedRows rows) (pc + 1)
    if start == stop then continue
    let pos := stop.toNat - 1
    let mutated := body.set pos ((body[pos]?.getD 0) ^^^ 1)
    if checkRv64CompactedScopedImage rows labels fallback mutated then
      throw (IO.userError s!"accepted an RV64 mutation at row {pc}")
    mutations := mutations + 1
  IO.println s!"{file}: accepted {rows.length} rows, {body.length} body bytes, rejected {mutations} changed rows"

def main : List String → IO Unit
  | [arm, x86, riscv] => do
    checkFile arm .arm
    checkFile x86 (.x86 false)
    checkRiscv riscv
  | _ => throw (IO.userError "expected AArch64, x86-64 and RV64 ELF paths")
