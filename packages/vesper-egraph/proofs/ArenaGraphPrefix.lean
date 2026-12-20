namespace Resumption.Vesper.Session
open Transfer ResumeEquations Scalar Temporaries

theorem entry_slots (b : SessionBuilder) : (branchEntry b).raw.f.slots = b.raw.f.slots := by
  let start := ensure (branchSelected b)
  let d := branchDestination b
  let built := make start d
  change (markAt (Transfer.recorded start d) start.position filledStatus).f.slots = _
  rw [markAt,(mark_fields _ _ _ _).1]
  exact (source_slots (Transfer.noResults built.2 built.1) built.1 start.position start.srcloc).trans
    (ensured_slots (branchSelected b))

theorem fill_slots (n : Nat) (body : Body) (b : SessionBuilder) :
    (fillBlocks n body b).2.raw.f.slots = b.raw.f.slots := by
  induction n generalizing body b with
  | zero => rfl
  | succ n ih =>
    rw [fillBlocks,ih]
    rfl

private theorem fill_frame (n : Nat) (body : Body) (b : SessionBuilder) :
    let out := fillBlocks n body b
    {body with blocks := out.1.blocks} = out.1 ∧ {b with raw := out.2.raw} = out.2 := by
  induction n generalizing body b with
  | zero => exact ⟨rfl,rfl⟩
  | succ n ih => exact ih (appendBlock body b) (firstBlock b).2

def blockStage (body : Body) (b : SessionBuilder) (count : UInt64) :=
  fillBlocks (count.toNat-1) (appendBlock body b) (branchEntry b)

def localStage (args : U) (i : Nat) (p : HomePacket) : Words :=
  ⟨args,(i+1+p.words.length).toUInt64⟩

theorem prefix_scope (body : Body) (b : SessionBuilder) (count : UInt64) (p : HomePacket)
    (lanes : Nat) (space : GraphRoom b (count.toNat-1) lanes)
    (scope : Scoped body) (empty : LocalWidths body 0) :
    let stage := blockStage body b count
    let prepared := p.fill stage.1
    GraphLayout (p.fill body) b count.toNat prepared stage.2 lanes ∧
      Scoped prepared ∧ LocalWidths prepared 0 ∧ prepared.svar = body.svar ∧
      prepared.snames = body.snames ∧ prepared.sreg = body.sreg ∧
      prepared.saddr = body.saddr ∧ stage.2.raw.f.slots = b.raw.f.slots := by
  intro stage prepared
  have layout := graph_layout b count.toNat lanes space body
  have fields : stage.1 = {appendBlock body b with blocks := stage.1.blocks} := layout.frame.fields
  refine ⟨tables_preserve_graph layout p,?_,?_,?_,?_,?_,?_,?_⟩
  · unfold prepared
    rw [fields]
    exact ⟨scope.names,scope.slots,scope.registers,scope.captures,scope.bound,scope.indices,scope.width⟩
  · unfold prepared
    rw [fields]
    exact ⟨empty.vars,empty.addresses,empty.kinds⟩
  · unfold prepared
    rw [fields]
    rfl
  · unfold prepared
    rw [fields]
    rfl
  · unfold prepared
    rw [fields]
    rfl
  · unfold prepared
    rw [fields]
    rfl
  · exact (fill_slots _ _ _).trans (entry_slots b)

theorem graph_prefix (base : GraphLoop) (blocks : Declare) (branch : BranchSeeds)
    (seed : HomeSeeds) (s : ParkSeeds) (search : LocalSearch) (ops : Scalar.Seeds)
    (body : Body) (b : SessionBuilder) (args names : U) (i : Nat)
    (count : UInt64) (p : HomePacket)
    (space : GraphRoom b (count.toNat-1) ((«Words::next» (localStage args i p)).1.toNat * localGroups))
    (fits : i+1+p.words.length < 2^64) (valid : p.Valid)
    (read : WordSpan args i (count :: p.words))
    (scope : Scoped body) (empty : LocalWidths body 0)
    (sources : SpillSources body (blockStage body b count).2)
    (capacity : b.raw.f.slots.size + («Words::next» (localStage args i p)).1.toNat ≤ invalid.toNat)
    (small : body.snames.size + («Words::next» (localStage args i p)).1.toNat < 2^64)
    (width : body.svar.size + («Words::next» (localStage args i p)).1.toNat < 2^64) :
    let w := localStage args i p
    let stop := («Words::next» w).1
    ∃ state builder, SlotGrowth b stop.toNat builder ∧ Scoped state ∧
      state.svar.size ≤ body.svar.size + stop.toNat ∧
      state.snames.size ≤ body.snames.size + stop.toNat ∧
      ∃ bound, ∀ k ≥ bound, «Body::graph_prefix$fuel» (m := Option) k body b ty_i64 ⟨args,i.toUInt64⟩ names =
        some (count,state,builder,localPacket ty_i64 stop stop.toNat 0 names («Words::next» w).2) := by
  intro w stop
  let start : Words := ⟨args,i.toUInt64⟩
  let next : Words := ⟨args,(i+1).toUInt64⟩
  let stage := blockStage body b count
  obtain ⟨head,tail⟩ := word_cons _ _ _ _ read
  have word : «Words::next» start = (count,next) := next_lane args i count (by omega) head
  have req : GraphRoom b ((graphCount start).toNat-1) (stop.toNat * localGroups) := by
    rw [graphCount,word]
    exact space
  have run := graph_exact base blocks branch body b start _ req
  dsimp only [allocatedGraph,graphCount] at run
  rw [word] at run
  obtain ⟨qb,hb⟩ := run
  obtain ⟨qh,hh⟩ := packed_homes seed args (i+1) p stage.1 fits valid tail
  obtain ⟨layout,preparedScope,zero,vars,keys,regs,addrs,slots⟩ := prefix_scope body b count p _ space scope empty
  have live : SpillSources (p.fill stage.1) stage.2 := by
    unfold SpillSources
    unfold stage
    rw [vars,regs,addrs]
    exact sources
  obtain ⟨state,last,⟨types,size,eq⟩,result,sv,sn,q,hl⟩ :=
    graph_locals_budget s search ops ty_i64 names w _ _ preparedScope zero live (by decide)
      (by rw [slots]; exact capacity) (by rw [keys]; exact small) (by rw [vars]; exact width) layout.registers
  rw [slots] at eq
  rw [vars] at sv
  rw [keys] at sn
  refine ⟨state,{stage.2 with raw := last.raw},⟨types,size,eq⟩,result,sv,sn,max qb (max qh q)+1,?_⟩
  intro k enough
  obtain ⟨j,rfl⟩ : ∃ j, k = j+1 := ⟨k-1,by omega⟩
  have a : «Body::graph_blocks$fuel» (m := Option) j body b start =
      some (count,stage.1,stage.2,next) := (hb j (by omega)).2
  have h : «Body::graph_homes$fuel» (m := Option) j stage.1 next =
      some ((),p.fill stage.1,w) := (hh j (by omega)).2
  change «Body::graph_prefix$fuel» (m := Option) (j+1) body b ty_i64 start names = _
  have frame : {body with blocks := stage.1.blocks} = stage.1 ∧ {b with raw := stage.2.raw} = stage.2 :=
    fill_frame _ (appendBlock body b) (branchEntry b)
  have homes := h
  conv at homes => lhs; arg 2; rw [← frame.1]
  simp only [«Body::graph_prefix$fuel»,a,Option.bind_eq_bind,Option.bind_some,homes]
  have loc := hl j (by omega)
  rw [← frame.2] at loc
  have rebuilt := congrArg (fun z : Body => {z with
    fhomes := (p.fill stage.1).fhomes
    homes := (p.fill stage.1).homes
    phomes := (p.fill stage.1).phomes}) frame.1
  change {body with
    blocks := stage.1.blocks
    fhomes := (p.fill stage.1).fhomes
    homes := (p.fill stage.1).homes
    phomes := (p.fill stage.1).phomes} = p.fill stage.1 at rebuilt
  change «Body::graph_locals$fuel» (m := Option) j (p.fill stage.1) _ _ _ _ = _ at loc
  rw [← rebuilt] at loc
  rw [loc]
  have helpers := congrArg SessionBuilder.helpers frame.2
  change b.helpers = stage.2.helpers at helpers
  simp only [Option.bind_some, Option.pure_def, helpers]
  rfl

end Resumption.Vesper.Session
