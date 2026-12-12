namespace VesperProofs.ClifConstructors

open Vesper

private def noIndex : UInt32 := 4294967295

theorem emitted_no_val :
    no_val = { kind := 2, a := noIndex, b := 0, ty := 0 } := rfl

theorem emitted_no_blk :
    no_blk = {
      p0 := 0, pn := 0, first := noIndex, last := noIndex,
      prev := noIndex, next := noIndex, placed := false, cold := false } := rfl

theorem emitted_no_ins :
    no_ins = {
      op := 0, eff := 0, cond := 0, imm := 0, off := 0, mem := 0,
      a0 := 0, an := 0, r0 := 0, rn := 0, d0 := 0, dn := 0,
      block := noIndex, prev := noIndex, next := noIndex } := rfl

theorem missing_value_has_invalid_index : no_val.a ≠ 0 := by decide
theorem missing_block_is_unplaced : no_blk.placed ≠ true := by decide
theorem missing_instruction_has_invalid_block : no_ins.block ≠ 0 := by decide

end VesperProofs.ClifConstructors
