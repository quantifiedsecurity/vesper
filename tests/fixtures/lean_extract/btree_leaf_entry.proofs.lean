namespace VesperProofs.BTreeLeafEntry

/-- The emitted stores update the two array views at the same index. -/
theorem emitted_write_leaf_entry (keys : Array K) (ids : Array UInt64) (slot : UInt64)
    (key : K) (id : UInt64) (keyBound : slot.toNat < keys.size) (idBound : slot.toNat < ids.size) :
    let result := Vesper.write_leaf_entry keys ids slot key id
    (result.2.1.toList, result.2.2.toList) =
      (Vesper.BTreeArenaWords.trySetView keys.toList slot.toNat key,
       Vesper.BTreeArenaWords.trySetView ids.toList slot.toNat id) := by
  simp [Vesper.write_leaf_entry, Vesper.BTreeArenaWords.trySetView, keyBound, idBound]

end VesperProofs.BTreeLeafEntry
