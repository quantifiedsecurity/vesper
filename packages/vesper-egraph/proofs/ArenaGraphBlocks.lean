namespace Resumption.Vesper.Scalar
open ResumeEquations Transfer Temporaries


-- The implicit first block exists even for a zero (or missing) count word.
-- Reserve one additional instruction for the branch from the outer graph.
structure BlockSpace (b : SessionBuilder) (spare : Nat) : Prop where
  ready : Ready b.raw
  sync : b.raw.ssa.preds.size = b.raw.f.blocks.size
  ids : b.raw.f.blocks.size + spare ≤ invalid.toNat

theorem fresh_number (b : SessionBuilder) (n : Nat) (room : BlockSpace b (n+1)) :
    let id := blockId b.raw.f
    id.toNat = b.raw.f.blocks.size ∧ id ≠ invalid := by
  have small : b.raw.f.blocks.size < invalid.toNat := by have := room.ids; omega
  have width : invalid.toNat < 2^32 := by decide
  have eq := narrow b.raw.f.blocks.size (by omega)
  exact ⟨eq,fun h => (Nat.ne_of_lt small) (eq.symm.trans (congrArg UInt32.toNat h))⟩

theorem fresh_graph_block (base : Declare) (b : SessionBuilder) (n : Nat)
    (room : BlockSpace b (n+1)) :
    makeFirst base b = firstBlock b ∧
      (∀ k, «create_block$fuel» (k+blockDepth+1) b = some (firstBlock b)) ∧
      BlockSpace (firstBlock b).2 n := by
  have create := create_empty b.raw room.ready (fresh_number b n room).1 room.sync base
  refine ⟨?_,?_,⟨⟨room.ready.1,room.ready.2⟩,?_,?_⟩⟩
  · simp only [makeFirst,opena,(create 0).1]
    rfl
  · intro k
    simp only [«create_block$fuel»,(create k).2,Option.bind_eq_bind,Option.bind_some]
    rfl
  · simp only [firstBlock,created,fresh,extendSsa,Array.size_push,room.sync]
  · simp only [firstBlock,created,fresh,Array.size_push]
    have := room.ids
    omega

structure BranchSeeds where
  checks : Checks
  args : Args
  build : BuildSeeds

def branchAt (s : BranchSeeds) (k : Nat) :=
  openInsJump (openJ (openX (checksAt s.checks k)) (openD (openA (args s.args k)))
    (actualBuild s.build k))

def branchTo (b : SessionBuilder) (id : UInt32) : SessionBuilder :=
  {b with raw := (emitJump (ensure (selected b.raw id #[])) (n32 b.raw.f.dests.size.toUInt64)).2}

theorem graph_jump (s : BranchSeeds) (b : SessionBuilder) (id : UInt32)
    (small : Small b.raw) (ready : Ready b.raw) (target : InRange id b.raw.f.blocks.size)
    (preds : b.raw.ssa.preds.size = b.raw.f.blocks.size) (ok : Writable b.raw) :
    Stable (fun k => branchAt s k b ⟨id⟩ #[])
      (fun k => «ins_jump$fuel» k b ⟨id⟩ #[]) ((),branchTo b id) := by
  obtain ⟨q,first⟩ := forward_jump s.checks s.args b.raw small ready id target #[]
    (by simp) (by simp)
  have writable : Writable (selected b.raw id #[]) := ⟨ok.position,ok.openBlock,ok.fits⟩
  obtain ⟨r,last⟩ := build_jump _ writable (preds.symm ▸ small.blocks) (n32 b.raw.f.dests.size.toUInt64) s.build
  dsimp only at last
  refine ⟨q+r+9,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+8+1 := ⟨k-9,by omega⟩
  constructor
  · have openRun := (first (m+8+1) (by omega)).1 (actualBuild s.build (m+8+1))
    rw [(last (m+8+1) (by omega)).1] at openRun
    unfold jumpExec at openRun
    simp only [branchAt,openInsJump,openRun]
    rfl
  · have fuel := (first m (by omega)).2
    rw [(last m (by omega)).2] at fuel
    unfold jumpFuel at fuel
    simp only [«ins_jump$fuel»,fuel,Option.map_some,Option.bind_eq_bind,Option.bind_some]
    rfl


-- Jump placement grows only the outer status entry. In particular, it
-- cannot fill the newly allocated target before we switch to that target.
structure BranchFields (b out : Builder) (bound : Nat) : Prop where
  ready : Ready out
  names : out.var_types = b.var_types
  results : out.f.results = b.f.results
  status : out.status.size ≤ bound

theorem branch_results (b : Builder) (d : UInt32) :
    (layOut b d).results = b.f.results := by
  have set (f : Func) (i loc : UInt32) : («Func::set_srcloc» f i loc).2.results = f.results := rfl
  simp only [layOut]
  split <;> simp only [set,append_results] <;> rfl

theorem branch_fields (b : Builder) (d : UInt32) (n : Nat)
    (ok : Writable b) (ready : Ready b) (inside : b.position.toNat < n)
    (status : b.status.size ≤ n) : BranchFields b (emitJump (ensure b) d).2 n := by
  have before : (ensure b).status.size ≤ n := by
    have size : (inserted b).status.size = b.status.size := by unfold inserted; split <;> rfl
    unfold ensure
    split
    · rw [markAt,(mark_fields _ _ _ _).2.2.2.2,size]
      omega
    · exact status
  obtain ⟨valid,_,_,kept⟩ := ensure_ready b ok ready
  have placed := branch_results (ensure b) d
  let a := ensure b
  let saved := Transfer.recorded a d
  have good : Ready saved := ⟨valid.1,valid.2⟩
  have marked := mark_fields saved a.position filledStatus (a.position.toNat+1-saved.status.size)
  constructor
  · have h := mark_ready saved a.position filledStatus (a.position.toNat+1-saved.status.size) good
    exact ⟨h.1,h.2⟩
  · exact (marked_types saved a.position filledStatus _).trans (ensured_types b).1
  · exact (congrArg Func.results marked.1).trans (placed.trans kept)
  · change (markAt saved a.position filledStatus).status.size ≤ n
    rw [markAt,marked.2.2.2.2]
    change (ensure b).status.size + ((ensure b).position.toNat+1-(ensure b).status.size) ≤ n
    rw [(ensured_types b).2]
    omega

theorem branch_target (b : Builder) (id : UInt32)
    (room : b.f.dests.size < 2^32) :
    («Func::dest» (selected b id #[]).f (n32 b.f.dests.size.toUInt64)).block = id := by
  simp only [«Func::dest»,«$block_Func::dest_0»,selected,push,widen,narrow _ room,
    Array.getElem?_push_size]
  rfl

theorem empty_predecessor (s : Ssa) (id : UInt32) (atEnd : id.toNat = s.preds.size) :
    predRow (extendSsa s) id = no_list := by
  simp only [predRow,extendSsa,widen,atEnd,Array.getElem?_push_size]
  rfl

theorem beyond_status (b : Builder) (id : UInt32) (ok : b.status.size ≤ id.toNat) :
    «Builder::is_filled» b id = false := by
  simp only [«Builder::is_filled»,«$block_Builder::is_filled_0»,«Builder::status_of»,
    «$block_Builder::status_of_0»,widen,Array.getElem?_eq_none ok]
  rfl


structure TableFrame (s t : Ssa) : Prop where
  keys : t.keys = s.keys
  defs : t.defs = s.defs
  used : t.used = s.used
  calls : t.call_kind = s.call_kind
  results : t.results = s.results

theorem table_frame {s t : Ssa} {n : Nat} (same : TableFrame s t) (room : Reserved s n) :
    Reserved t n := by
  have shape := room.table.shape
  refine ⟨⟨⟨?_,?_,?_⟩,same_index same.keys.symm room.table.indexed,?_⟩,?_,?_,?_,?_,?_⟩
  · rw [same.keys,same.defs]; exact shape.aligned
  · rw [same.keys]; exact shape.power
  · rw [same.keys]; exact shape.spare
  · unfold needsGrowth capacity
    rw [same.keys,same.used]
    exact room.table.growth
  · rw [same.keys]; exact room.bounded
  · rw [same.keys]; exact room.enough
  · rw [same.used]; exact room.arithmetic
  · rw [same.keys]; exact room.vacantSlots
  · rw [same.keys,same.used]; exact room.balance

structure FirstIncoming (s : Ssa) (id inst : UInt32) (out : Ssa) : Prop where
  count : «Ssa::npreds» out id = 1
  latest : «Ssa::pred» out id 0 = inst
  length : out.preds.size = s.preds.size+1
  table : TableFrame s out

theorem branch_predecessor (s : Ssa) (id inst : UInt32) (atEnd : id.toNat = s.preds.size)
    (room : s.pred_pool.size < 2^32) :
    FirstIncoming s id inst (register (extendSsa s) id inst) := by
  have empty := empty_predecessor s id atEnd
  have existing : id.toNat < (extendSsa s).preds.size := by
    simp only [extendSsa,Array.size_push,atEnd,Nat.lt_succ_self]
  have saved := registered (extendSsa s) id inst existing room
    (by rw [empty]; decide) (by rw [empty]; exact fun h => (h rfl).elim)
  have old : «Ssa::npreds» (extendSsa s) id = 0 := congrArg Resumption.Vesper.List.ln empty
  have cnt := saved.count
  have latest := saved.latest
  rw [old] at cnt latest
  have prepared : prepare (extendSsa s) id = extendSsa s := by
    rw [prepare,show id.toNat+1-(extendSsa s).preds.size = 0 by omega]
    rfl
  refine ⟨UInt32.toNat_inj.mp cnt,latest,?_,?_⟩
  · simp only [register,prepared,Array.size_setIfInBounds]
    simp only [extendSsa,Array.size_push]
  · simp only [register,prepared]
    exact ⟨rfl,rfl,rfl,rfl,rfl⟩

def initialBranch (b : SessionBuilder) :=
  branchTo (firstBlock b).2 (firstBlock b).1.id

def branchEntry (b : SessionBuilder) : SessionBuilder :=
  let after := initialBranch b
  {after with raw := {after.raw with position := blockId b.raw.f}}

structure GraphRoom (b : SessionBuilder) (extra lanes : Nat) : Prop where
  blocks : BlockSpace b (extra+1)
  registers : RegisterRoom b lanes
  status : b.raw.status.size ≤ b.raw.f.blocks.size
  insts : b.raw.f.insts.size + 1 + (initializerBudget * lanes + followingRows) ≤ invalid.toNat
  dests : b.raw.f.dests.size < 2^32
  pool : b.raw.ssa.pred_pool.size < 2^32

def branchSelected (b : SessionBuilder) :=
  selected (firstBlock b).2.raw (blockId b.raw.f) #[]

def branchDestination (b : SessionBuilder) := n32 b.raw.f.dests.size.toUInt64

structure EntryFacts (b : SessionBuilder) : Prop where
  stored : Stored (branchSelected b) (branchDestination b) (initialBranch b).raw
  fields : BranchFields (branchSelected b) (initialBranch b).raw b.raw.f.blocks.size
  incoming : FirstIncoming b.raw.ssa (blockId b.raw.f) (initialBranch b).raw.last
    (initialBranch b).raw.ssa

theorem entry_facts (b : SessionBuilder) (extra lanes : Nat) (room : GraphRoom b extra lanes) :
    EntryFacts b := by
  let a := branchSelected b
  let d := branchDestination b
  have rows := room.registers.rows
  have outer : a.position.toNat < b.raw.f.blocks.size := rows.inside
  have inside : a.position.toNat < a.f.blocks.size := by
    simp only [a,branchSelected,selected,push,firstBlock,created,fresh,Array.size_push]
    exact Nat.lt_succ_of_lt outer
  have small : a.f.insts.size < invalid.toNat := by
    change b.raw.f.insts.size < _
    have := room.insts
    omega
  have ready : Ready a := ⟨rows.ready.1,rows.ready.2⟩
  have ok : Writable a := ⟨rows.writable.position,rows.writable.openBlock,rows.writable.fits⟩
  refine ⟨inserted_jump a d small inside,branch_fields a d _ ok ready outer room.status,?_⟩
  have target : («Func::dest» a.f d).block = blockId b.raw.f :=
    branch_target (firstBlock b).2.raw (blockId b.raw.f) room.dests
  have incoming : (initialBranch b).raw.ssa =
      register (extendSsa b.raw.ssa) (blockId b.raw.f) (initialBranch b).raw.last := by
    have eq := registration_row a d small inside
    dsimp only at eq
    rw [target] at eq
    exact eq
  rw [incoming]
  exact branch_predecessor _ _ _
    ((fresh_number b extra room.blocks).1.trans room.blocks.sync.symm) room.pool


theorem branch_length (b : SessionBuilder) (h : EntryFacts b) :
    (initialBranch b).raw.f.blocks.size = b.raw.f.blocks.size+1 := by
  rw [h.stored.kept.blocks]
  exact Array.size_push (xs := b.raw.f.blocks) no_block

def moveEntry (b out : SessionBuilder) : SessionBuilder :=
  {out with raw := {out.raw with position := blockId b.raw.f}}

theorem moved_capacity (b : SessionBuilder) (extra lanes : Nat) (room : GraphRoom b extra lanes)
    (after : SessionBuilder) (stored : Stored (branchSelected b) (branchDestination b) after.raw)
    (fields : BranchFields (branchSelected b) after.raw b.raw.f.blocks.size)
    (incoming : FirstIncoming b.raw.ssa (blockId b.raw.f) after.raw.last after.raw.ssa)
    (length : after.raw.f.blocks.size = b.raw.f.blocks.size+1) :
    BlockSpace (moveEntry b after) extra ∧ RegisterRoom (moveEntry b after) lanes := by
  let out := after.raw
  change out.f.blocks.size = b.raw.f.blocks.size+1 at length
  let id := blockId b.raw.f
  have rows := room.registers.rows
  have number : id.toNat = b.raw.f.blocks.size := (fresh_number b extra room.blocks).1
  have fresh := (fresh_number b extra room.blocks).2
  have width : invalid.toNat < 2^32 := by decide
  have capacity := room.blocks.ids
  have count : out.status.size ≤ b.raw.f.blocks.size := fields.status
  have writable : Writable (moveEntry b after).raw :=
    ⟨fresh,beyond_status out id (by omega),show out.status.size < 2^64 by omega⟩
  have ready : Ready (moveEntry b after).raw := ⟨fields.ready.1,fields.ready.2⟩
  have booked := incoming.table
  have reserve := table_frame booked room.registers.reserve
  refine ⟨⟨ready,?_,?_⟩,⟨ready,writable,?_,?_,?_,?_,?_⟩,?_,reserve,?_,?_⟩
  · change out.ssa.preds.size = out.f.blocks.size
    rw [length]
    exact incoming.length.trans (congrArg Nat.succ room.blocks.sync)
  · change out.f.blocks.size + extra ≤ invalid.toNat
    omega
  · change id.toNat < out.f.blocks.size
    omega
  · change after.raw.f.insts.size + _ ≤ _
    rw [stored.count]
    exact room.insts
  · change after.raw.f.vals.size + _ ≤ _
    rw [stored.kept.vals]
    exact rows.vals
  · change after.raw.f.args.size + _ < _
    rw [stored.kept.args]
    change (b.raw.f.args ++ (#[] : I)).size + _ < _
    rw [Array.append_empty]
    exact rows.args
  · change after.raw.f.results.size + _ ≤ _
    rw [fields.results]
    exact rows.results
  · change after.raw.var_types.size + _ + 1 < _
    rw [fields.names]
    exact room.registers.names
  · change after.raw.ssa.call_kind.size = 0
    rw [booked.calls]
    exact room.registers.idle
  · change after.raw.ssa.results.size < 2^64
    rw [booked.results]
    exact room.registers.stack

theorem entry_capacity (b : SessionBuilder) (extra lanes : Nat) (room : GraphRoom b extra lanes)
    (h : EntryFacts b) :
    BlockSpace (branchEntry b) extra ∧ RegisterRoom (branchEntry b) lanes :=
  moved_capacity b extra lanes room _ h.stored h.fields h.incoming (branch_length b h)

theorem enter_graph (s : BranchSeeds) (b : SessionBuilder) (extra lanes : Nat)
    (room : GraphRoom b extra lanes) (h : EntryFacts b) :
    let made := firstBlock b
    Stable (fun k => branchAt s k made.2 made.1 #[])
      (fun k => «ins_jump$fuel» k made.2 made.1 #[]) ((),initialBranch b) ∧
    (switch_to_block (initialBranch b) made.1).2 = branchEntry b := by
  intro made
  have ready : Ready made.2.raw := ⟨room.blocks.ready.1,room.blocks.ready.2⟩
  have ok := room.registers.rows.writable
  have live : Writable made.2.raw := ⟨ok.position,ok.openBlock,ok.fits⟩
  have sync : made.2.raw.ssa.preds.size = made.2.raw.f.blocks.size := by
    simp only [made,firstBlock,created,fresh,extendSsa,Array.size_push,room.blocks.sync]
  have width : invalid.toNat < 2^32 := by decide
  have capacity := room.blocks.ids
  have vals : b.raw.f.vals.size + _ ≤ invalid.toNat := room.registers.rows.vals
  have small : Small made.2.raw :=
    ⟨by rw [ready.1]; decide,
      by change (b.raw.f.blocks.push no_block).size < 2^64; rw [Array.size_push]; omega,
      by change b.raw.f.vals.size < 2^64; omega⟩
  obtain ⟨index,nonzero⟩ := fresh_number b extra room.blocks
  have valid : InRange made.1.id made.2.raw.f.blocks.size := by
    refine ⟨nonzero,?_⟩
    change (blockId b.raw.f).toNat < (b.raw.f.blocks.push no_block).size
    rw [index,Array.size_push]
    exact Nat.lt_succ_self _
  refine ⟨graph_jump s made.2 made.1.id small ready valid sync live,?_⟩
  have bounds : (initialBranch b).raw.f.blocks.size = made.2.raw.f.blocks.size :=
    h.stored.kept.blocks
  have fits : (initialBranch b).raw.f.blocks.size < 2^64 := bounds.symm ▸ small.blocks
  have target : InRange made.1.id (initialBranch b).raw.f.blocks.size := bounds.symm ▸ valid
  simp only [switch_to_block,«$block_switch_to_block_0»,«Builder::switch_to_block»,
    «$block_Builder::switch_to_block_0»,«$block_Builder::switch_to_block_2»,
    «$block_Builder::switch_to_block_3»,no_error _ h.fields.ready,accepted_block _ _ fits target,
    Bool.not_true,Bool.false_eq_true,ite_false]
  rfl


def appendBlock (body : Body) (b : SessionBuilder) :=
  {body with blocks := body.blocks.push (blockId b.raw.f)}

def fillBlocks : Nat → Body → SessionBuilder → Body × SessionBuilder
  | 0, body, b => (body,b)
  | n+1, body, b => fillBlocks n (appendBlock body b) (firstBlock b).2

abbrev GraphLoop :=
  UInt64 → UInt64 → UInt64 → SessionBuilder → Body → Words → UInt64 × Body × SessionBuilder × Words

def allocating (base : GraphLoop) (seed : Declare) : Nat → GraphLoop
  | 0 => base
  | n+1 => openGraphBlocks1 (allocating base seed n) (makeFirst seed)

theorem graph_loop (base : GraphLoop) (seed : Declare) (n : Nat) (i stop : UInt64)
    (span : n = stop.toNat - i.toNat) (body : Body) (b : SessionBuilder) (w : Words)
    (room : BlockSpace b n) :
    let out := fillBlocks n body b
    Stable (fun k => allocating base seed k i stop stop b body w)
      (fun k => «$block_Body::graph_blocks_1$fuel» k i stop stop b body w)
      (stop,out.1,out.2,w) := by
  induction n generalizing i body b with
  | zero =>
    refine ⟨2,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ : ∃ m, k = m+2 := ⟨k-2,by omega⟩
    have done : ¬i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    dsimp only
    rw [allocating,«$block_Body::graph_blocks_1$fuel»]
    simp only [openGraphBlocks1,
      «$block_Body::graph_blocks_3$fuel»,decide_eq_false done,Bool.false_eq_true,ite_false,fillBlocks]
    exact ⟨rfl,rfl⟩
  | succ n ih =>
    have more : i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    have inc : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := stop.toNat_lt; omega)]
    obtain ⟨made,fueled,next⟩ := fresh_graph_block seed b n room
    obtain ⟨q,later⟩ := ih (i+1) (by omega) (appendBlock body b) (firstBlock b).2 next
    refine ⟨q+blockDepth+3,?_⟩
    intro k hk
    obtain ⟨m,rfl⟩ : ∃ m, k = m+blockDepth+3 := ⟨k-(blockDepth+3),by omega⟩
    dsimp only
    rw [allocating,«$block_Body::graph_blocks_1$fuel»]
    simp only [openGraphBlocks1,
      «$block_Body::graph_blocks_2$fuel»,«$block_Body::graph_blocks_4$fuel»,
      decide_eq_true more,ite_true,made,fueled m,Option.bind_eq_bind,Option.bind_some,fillBlocks]
    exact ⟨(later (m+blockDepth+2) (by omega)).1,(later (m+blockDepth) (by omega)).2⟩


theorem reserve_block (b : SessionBuilder) (n : Nat) (room : RegisterRoom b n) :
    RegisterRoom (firstBlock b).2 n := by
  have rows := room.rows
  have write : Writable (firstBlock b).2.raw :=
    ⟨rows.writable.position,rows.writable.openBlock,rows.writable.fits⟩
  have saved : TableFrame b.raw.ssa (firstBlock b).2.raw.ssa := ⟨rfl,rfl,rfl,rfl,rfl⟩
  refine ⟨⟨⟨rows.ready.1,rows.ready.2⟩,write,?_,rows.insts,rows.vals,rows.args,rows.results⟩,
    room.names,table_frame saved room.reserve,room.idle,room.stack⟩
  change b.raw.position.toNat < (b.raw.f.blocks.push no_block).size
  rw [Array.size_push]
  exact Nat.lt_succ_of_lt rows.inside

structure BlockFill (n : Nat) (body : Body) (b : SessionBuilder)
    (final : Body) (last : SessionBuilder) : Prop where
  length : final.blocks.size = body.blocks.size+n
  count : last.raw.f.blocks.size = b.raw.f.blocks.size+n
  fields : final = {body with blocks := final.blocks}
  keep : ∀ j : Nat, j < body.blocks.size → final.blocks[j]? = body.blocks[j]?
  fresh : ∀ j : Nat, j < n → ∃ id : UInt32, final.blocks[body.blocks.size+j]? = some id ∧
    id.toNat = b.raw.f.blocks.size+j ∧ id ≠ invalid ∧ «Ssa::npreds» last.raw.ssa id = 0
  preds : ∀ id : UInt32, id.toNat < b.raw.f.blocks.size →
    predRow last.raw.ssa id = predRow b.raw.ssa id
  pool : last.raw.ssa.pred_pool = b.raw.ssa.pred_pool
  position : last.raw.position = b.raw.position
  instruction : last.raw.last = b.raw.last
  rows : last.raw.f.insts = b.raw.f.insts
  destinations : last.raw.f.dests = b.raw.f.dests
  sync : last.raw.ssa.preds.size = last.raw.f.blocks.size
  table : TableFrame b.raw.ssa last.raw.ssa

theorem graph_fill (n : Nat) (body : Body) (b : SessionBuilder) (space : BlockSpace b n)
    (lanes : Nat) (room : RegisterRoom b lanes) :
    let out := fillBlocks n body b
    BlockFill n body b out.1 out.2 ∧ RegisterRoom out.2 lanes := by
  induction n generalizing b body with
  | zero =>
    exact ⟨⟨rfl,rfl,rfl,fun _ _ => rfl,fun _ j => (Nat.not_lt_zero _ j).elim,
      fun _ _ => rfl,rfl,rfl,rfl,rfl,rfl,space.sync,⟨rfl,rfl,rfl,rfl,rfl⟩⟩,room⟩
  | succ n ih =>
    let mid := (firstBlock b).2
    let next := appendBlock body b
    let out := fillBlocks n next mid
    have size : mid.raw.f.blocks.size = b.raw.f.blocks.size+1 := Array.size_push (xs := b.raw.f.blocks) no_block
    have count : next.blocks.size = body.blocks.size+1 := Array.size_push (xs := body.blocks) (blockId b.raw.f)
    have ready : BlockSpace mid n := by
      refine ⟨⟨space.ready.1,space.ready.2⟩,?_,?_⟩
      · simp only [mid,firstBlock,created,extendSsa,Array.size_push,space.sync,fresh]
      · rw [size]
        have := space.ids
        omega
    obtain ⟨kept,good⟩ := ih next mid ready (reserve_block b lanes room)
    change BlockFill (n+1) body b out.1 out.2 ∧ RegisterRoom out.2 lanes
    have frame : TableFrame b.raw.ssa out.2.raw.ssa := ⟨kept.table.keys,kept.table.defs,
      kept.table.used,kept.table.calls,kept.table.results⟩
    refine ⟨⟨?_,?_,kept.fields,?_,?_,?_,kept.pool,kept.position,kept.instruction,kept.rows,
      kept.destinations,kept.sync,frame⟩,good⟩
    · exact kept.length.trans (by rw [count]; omega)
    · exact kept.count.trans (by rw [size]; omega)
    · intro j lt
      rw [kept.keep j (by omega)]
      rw [Array.getElem?_eq_getElem lt]
      exact Array.getElem?_push_lt lt
    · intro j lt
      cases j with
      | zero =>
        obtain ⟨index,valid⟩ := fresh_number b n space
        have under : (blockId b.raw.f).toNat < mid.raw.f.blocks.size := by omega
        refine ⟨blockId b.raw.f,?_,index,valid,?_⟩
        · rw [kept.keep _ (by omega)]
          exact Array.getElem?_push_size
        · have empty : predRow mid.raw.ssa (blockId b.raw.f) = no_list :=
            empty_predecessor _ _ (index.trans space.sync.symm)
          exact congrArg Resumption.Vesper.List.ln ((kept.preds _ under).trans empty)
      | succ j =>
        obtain ⟨id,slot,index,valid,empty⟩ := kept.fresh j (by omega)
        refine ⟨id,?_,by omega,valid,empty⟩
        rw [show body.blocks.size+(j+1) = next.blocks.size+j by omega]
        exact slot
    · intro id lt
      rw [kept.preds id (by omega)]
      have under : id.toNat < b.raw.ssa.preds.size := by rw [space.sync]; exact lt
      simp only [mid,firstBlock,created,extendSsa,predRow,widen,Array.getElem?_push_lt under,
        Array.getElem?_eq_getElem under]


def graphAt (base : GraphLoop) (seed : Declare) (s : BranchSeeds) (k : Nat) :=
  openGraphBlocks (allocating base seed k) (makeFirst seed) (branchAt s k)

def graphCount (w : Words) := («Words::next» w).1

def allocatedGraph (body : Body) (b : SessionBuilder) (w : Words) :=
  fillBlocks ((graphCount w).toNat-1) (appendBlock body b) (branchEntry b)

theorem graph_exact (base : GraphLoop) (seed : Declare) (s : BranchSeeds)
    (body : Body) (b : SessionBuilder) (w : Words) (lanes : Nat)
    (space : GraphRoom b ((graphCount w).toNat-1) lanes) :
    let out := allocatedGraph body b w
    Stable (fun k => graphAt base seed s k body b w)
      (fun k => «Body::graph_blocks$fuel» k body b w)
      (graphCount w,out.1,out.2,(«Words::next» w).2) := by
  have facts := entry_facts b _ _ space
  obtain ⟨made,fueled,_⟩ := fresh_graph_block seed b _ space.blocks
  obtain ⟨⟨q,jump⟩,switched⟩ := enter_graph s b _ _ space facts
  obtain ⟨r,later⟩ := graph_loop base seed ((graphCount w).toNat-1) 1 (graphCount w)
    rfl (appendBlock body b) (branchEntry b) («Words::next» w).2 (entry_capacity b _ _ space facts).1
  refine ⟨q+r+blockDepth+3,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+blockDepth+1+2 := ⟨k-(blockDepth+3),by omega⟩
  let t := m+blockDepth+1
  have created : «create_block$fuel» t b = some (firstBlock b) := fueled m
  have openJump := (jump (t+2) (by unfold t; omega)).1
  have fuelJump := (jump t (by unfold t; omega)).2
  dsimp only at openJump fuelJump
  dsimp only
  simp only [graphAt,openGraphBlocks,«Body::graph_blocks$fuel»,«$block_Body::graph_blocks_0$fuel»,
    show Array.emptyWithCapacity (α := UInt32) 0 = #[] from rfl,made,created,
    Option.bind_eq_bind,Option.bind_some,show m+blockDepth+1 = t from rfl,
    commit_helpers b (firstBlock b).2 rfl,openJump,fuelJump,commit_helpers b (initialBranch b) rfl,switched,commit_helpers b (branchEntry b) rfl]
  exact ⟨(later (t+2) (by unfold t; omega)).1,(later t (by unfold t; omega)).2⟩


-- After an arbitrary number of additional allocations the actual instruction,
-- destination, predecessor pool and SSA reads still agree at the entry.
structure EntryLink (before after : SessionBuilder) : Prop where
  position : after.raw.position = blockId before.raw.f
  source : (placedRow after.raw).block = before.raw.position
  instruction : (placedRow after.raw).cat = jumpCat
  arity : (placedRow after.raw).dn = 1
  results : (placedRow after.raw).rn = 0
  fresh : after.raw.last.toNat = before.raw.f.insts.size
  destination : («Func::dest» after.raw.f (placedRow after.raw).d0).block = after.raw.position
  empty : («Func::dest» after.raw.f (placedRow after.raw).d0).an = 0
  count : «Ssa::npreds» after.raw.ssa after.raw.position = 1
  latest : «Ssa::pred» after.raw.ssa after.raw.position 0 = after.raw.last

theorem empty_destination (b : Builder) (id : UInt32) (room : b.f.dests.size < 2^32) :
    («Func::dest» (selected b id #[]).f (n32 b.f.dests.size.toUInt64)).an = 0 := by
  simp only [«Func::dest»,«$block_Func::dest_0»,selected,push,widen,narrow _ room,
    Array.getElem?_push_size]
  rfl

theorem entry_link (b : SessionBuilder) (n lanes : Nat) (room : GraphRoom b n lanes)
    (facts : EntryFacts b) (body final : Body) (last : SessionBuilder)
    (fill : BlockFill n (appendBlock body b) (branchEntry b) final last) : EntryLink b last := by
  let id := blockId b.raw.f
  let first := (initialBranch b).raw
  have pos : last.raw.position = id := fill.position
  have code : last.raw.f.insts = first.f.insts := fill.rows
  have latest : last.raw.last = first.last := fill.instruction
  have inst : placedRow last.raw = placedRow first := by
    simp only [placedRow,«Func::inst»,«$block_Func::inst_0»,code,latest]
  have dests : last.raw.f.dests = (branchSelected b).f.dests :=
    fill.destinations.trans facts.stored.kept.dests
  have dest : «Func::dest» last.raw.f (placedRow last.raw).d0 =
      «Func::dest» (branchSelected b).f (branchDestination b) := by
    have index : (placedRow last.raw).d0 = branchDestination b :=
      (congrArg InstData.d0 inst).trans facts.stored.start
    simp only [«Func::dest»,«$block_Func::dest_0»,index,dests]
  have valid : id.toNat < (branchEntry b).raw.f.blocks.size := by
    change (blockId b.raw.f).toNat < (initialBranch b).raw.f.blocks.size
    rw [(fresh_number b n room.blocks).1,branch_length b facts]
    exact Nat.lt_succ_self _
  have row : predRow last.raw.ssa id = predRow first.ssa id := fill.preds id valid
  have pool : last.raw.ssa.pred_pool = first.ssa.pred_pool := fill.pool
  constructor
  · exact pos
  · rw [inst]; exact facts.stored.source
  · rw [inst]; exact facts.stored.op
  · rw [inst]; exact facts.stored.arity
  · rw [inst]; exact facts.stored.results
  · rw [latest]; exact facts.stored.fresh
  · rw [dest,pos]; exact branch_target (firstBlock b).2.raw id room.dests
  · rw [dest]; exact empty_destination (firstBlock b).2.raw id room.dests
  · rw [pos]
    exact (congrArg Resumption.Vesper.List.ln row).trans facts.incoming.count
  · rw [pos,latest,pred_read,row,pool,← pred_read]
    exact facts.incoming.latest

structure GraphLayout (body : Body) (b : SessionBuilder) (count : Nat)
    (final : Body) (last : SessionBuilder) (lanes : Nat) : Prop where
  frame : BlockFill (count-1) (appendBlock body b) (branchEntry b) final last
  jump : EntryLink b last
  blocks : final.blocks.size = body.blocks.size + max 1 count
  total : last.raw.f.blocks.size = b.raw.f.blocks.size + max 1 count
  ids : ∀ j, j < max 1 count → ∃ id : UInt32, final.blocks[body.blocks.size+j]? = some id ∧
    id.toNat = b.raw.f.blocks.size+j ∧ id ≠ invalid ∧
    «Ssa::npreds» last.raw.ssa id = if j = 0 then 1 else 0
  registers : RegisterRoom last lanes

theorem graph_layout (b : SessionBuilder) (n lanes : Nat) (room : GraphRoom b (n-1) lanes)
    (body : Body) :
    let out := fillBlocks (n-1) (appendBlock body b) (branchEntry b)
    GraphLayout body b n out.1 out.2 lanes := by
  have facts := entry_facts b _ _ room
  obtain ⟨space,capacity⟩ := entry_capacity b _ _ room facts
  obtain ⟨fill,registers⟩ := graph_fill (n-1) (appendBlock body b) (branchEntry b) space lanes capacity
  have jump := entry_link b _ _ room facts body _ _ fill
  have size : (appendBlock body b).blocks.size = body.blocks.size+1 :=
    Array.size_push (xs := body.blocks) (blockId b.raw.f)
  have total : (branchEntry b).raw.f.blocks.size = b.raw.f.blocks.size+1 := branch_length b facts
  refine ⟨fill,jump,fill.length.trans ?_,fill.count.trans ?_,?_,registers⟩
  · rw [size]; omega
  · rw [total]; omega
  · intro j lt
    cases j with
    | zero =>
      obtain ⟨number,valid⟩ := fresh_number b _ room.blocks
      refine ⟨blockId b.raw.f,?_,number,valid,?_⟩
      · exact (fill.keep body.blocks.size (by omega)).trans Array.getElem?_push_size
      · rw [← jump.position]
        exact jump.count
    | succ j =>
      obtain ⟨id,slot,number,valid,empty⟩ := fill.fresh j (by omega)
      refine ⟨id,?_,by omega,valid,empty⟩
      rw [show body.blocks.size+(j+1) = (appendBlock body b).blocks.size+j by omega]
      exact slot


theorem graph_word (w : Words) :
    «Words::next» w = (w.args[w.at.toNat]?.getD 0,⟨w.args,w.at+1⟩) := by
  cases h : w.args[w.at.toNat]? <;>
    simp only [«Words::next»,«$block_Words::next_0»,«Words::arg»,«$block_Words::arg_0»,h] <;> rfl

theorem graph_stream (base : GraphLoop) (seed : Declare) (s : BranchSeeds)
    (body : Body) (b : SessionBuilder) (w : Words) (lanes : Nat)
    (space : GraphRoom b ((w.args[w.at.toNat]?.getD 0).toNat-1) lanes) :
    let count := w.args[w.at.toNat]?.getD 0
    ∃ final last, GraphLayout body b count.toNat final last lanes ∧
      Stable (fun k => graphAt base seed s k body b w)
        (fun k => «Body::graph_blocks$fuel» k body b w)
        (count,final,last,⟨w.args,w.at+1⟩) := by
  intro count
  have exactCount : graphCount w = count := congrArg Prod.fst (graph_word w)
  have fits : GraphRoom b ((graphCount w).toNat-1) lanes := by rw [exactCount]; exact space
  have run := graph_exact base seed s body b w lanes fits
  dsimp only [allocatedGraph] at run
  rw [exactCount,graph_word] at run
  exact ⟨_,_,graph_layout b count.toNat lanes space body,run⟩

-- The two helpers are not adjacent in Body::graph. This supplies the full
-- register postcondition for the returned state. Intervening field-home
-- and local initialization still need their own preservation argument.
theorem graph_registers (base : GraphLoop) (seed : Declare) (s : BranchSeeds)
    (init : InitLoop) (ops : Seeds) (body : Body) (b : SessionBuilder) (w : Words)
    (before lanes after : U) (start : EmptyRegisters body)
    (fits : before.size+1+lanes.size < 2^64)
    (space : GraphRoom b ((w.args[w.at.toNat]?.getD 0).toNat-1) lanes.size) :
    let count := w.args[w.at.toNat]?.getD 0
    let input := registerPacket before lanes after
    ∃ mid current final last, GraphLayout body b count.toNat mid current lanes.size ∧
      Stable (fun k => graphAt base seed s k body b w)
        (fun k => «Body::graph_blocks$fuel» k body b w)
        (count,mid,current,⟨w.args,w.at+1⟩) ∧
      InitializedRegisters mid current lanes final last ∧
      Stable (fun k => declareAt init ops k mid current input)
        (fun k => «Body::declare_registers$fuel» k mid current input)
        ((lanes.size.toUInt64,(before.size+1).toUInt64),final,last,⟨input.args,(before.size+1+lanes.size).toUInt64⟩) := by
  obtain ⟨mid,current,layout,run⟩ := graph_stream base seed s body b w lanes.size space
  have empty : EmptyRegisters mid := by
    rw [layout.frame.fields]
    exact ⟨⟨start.aligned.1,start.aligned.2⟩,start.empty⟩
  obtain ⟨final,last,ready,setup⟩ := register_stream init ops current mid before lanes after empty
    fits layout.registers
  exact ⟨mid,current,final,last,layout,run,ready,setup⟩

end Resumption.Vesper.Scalar
