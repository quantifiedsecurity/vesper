namespace VesperProofs.ClifStores

theorem emitted_put_blk (graph : Vesper.Func) (index : UInt64) (row : Vesper.Blk) :
    Vesper.put_blk graph index row =
      ((), { graph with blks := graph.blks.setIfInBounds index.toNat row }) := rfl

theorem emitted_put_inst (graph : Vesper.Func) (index : UInt64) (row : Vesper.Ins) :
    Vesper.put_inst graph index row =
      ((), { graph with insts := graph.insts.setIfInBounds index.toNat row }) := rfl

end VesperProofs.ClifStores
