namespace Resumption.Vesper.Session
open Transfer ResumeEquations

structure LocalRow (d : InstData) : Prop where
  jump : d.cat ≠ jumpCat
  branch : d.cat ≠ brifCat
  table : d.cat ≠ tableCat

def installed (b : Builder) (d : InstData) : UInt32 × Builder :=
  let i := («Func::make_inst» b.f d).1
  let out := Transfer.place b d
  let final := if is_terminator d.cat then markAt out b.position filledStatus else out
  (i,{ final with last := i })

theorem local_run (b next : Builder) (d : InstData) (rowOK : LocalRow d)
    (seed : BuildSeeds) (k : Nat)
    (enter : openH (openF (updateAt seed.status k)) b = (true,next))
    (marked : openF (updateAt seed.status k) (Transfer.place next d) next.position filledStatus =
        ((),markAt (Transfer.place next d) next.position filledStatus)) :
    actualBuild seed k b d #[] = installed next d := by
  have empty := (no_results («Func::make_inst» next.f d).2 («Func::make_inst» next.f d).1 seed.results k).1
  have jump := beq_eq_false_iff_ne.mpr rowOK.jump
  have branch := beq_eq_false_iff_ne.mpr rowOK.branch
  have table := beq_eq_false_iff_ne.mpr rowOK.table
  unfold jumpCat at jump
  unfold brifCat at branch
  unfold tableCat at table
  cases loc : next.srcloc != invalid <;>
    simp only [Transfer.place,loc,filledStatus,Bool.false_eq_true,ite_false,ite_true] at marked <;>
    simp only [invalid,«$block_invalid_0»,Id.run,pure] at loc <;>
    cases term : is_terminator d.cat <;>
    simp (config := { implicitDefEqProofs := false }) only [actualBuild,openB,enter,Bool.not_true,make_inst_frame,empty,loc,jump,branch,table,term,marked]
  all_goals
    simp only [installed,Transfer.place,invalid,«$block_invalid_0»,Id.run,pure,loc,term]
    try conv => rhs; rw [← mark_frame]
    rfl

abbrev buildDepth : Nat := 14
abbrev enterDepth : Nat := 12
abbrev resultDepth : Nat := 6

theorem local_fuel (b next : Builder) (d : InstData) (rowOK : LocalRow d)
    (seed : BuildSeeds) (k : Nat)
    (enter : «Builder::ensure_inserted_block$fuel» (k+enterDepth) b = some (true,next))
    (marked : «Builder::set_status$fuel» (k+1) (Transfer.place next d) next.position filledStatus =
        some ((),markAt (Transfer.place next d) next.position filledStatus)) :
    «Builder::build$fuel» (k+buildDepth) b d #[] = some (installed next d) := by
  have empty := (no_results («Func::make_inst» next.f d).2 («Func::make_inst» next.f d).1
    seed.results (k+resultDepth)).2
  have jump := beq_eq_false_iff_ne.mpr rowOK.jump
  have branch := beq_eq_false_iff_ne.mpr rowOK.branch
  have table := beq_eq_false_iff_ne.mpr rowOK.table
  unfold jumpCat at jump
  unfold brifCat at branch
  unfold tableCat at table
  cases loc : next.srcloc != invalid <;>
    simp only [Transfer.place,loc,filledStatus,Bool.false_eq_true,ite_false,ite_true] at marked <;>
    simp only [invalid,«$block_invalid_0»,Id.run,pure] at loc <;>
    cases term : is_terminator d.cat <;>
    simp (config := { implicitDefEqProofs := false }) only [«Builder::build$fuel»,«$block_Builder::build_0$fuel»,«$block_Builder::build_2$fuel»,
      «$block_Builder::build_3$fuel»,«$block_Builder::build_5$fuel»,«$block_Builder::build_6$fuel»,
      «$block_Builder::build_7$fuel»,«$block_Builder::build_9$fuel»,«$block_Builder::build_12$fuel»,
      «$block_Builder::build_18$fuel»,«$block_Builder::build_19$fuel»,«$block_Builder::build_13$fuel»,
      «$block_Builder::build_10$fuel»,«$block_Builder::build_34$fuel»,«$block_Builder::build_35$fuel»,
      «$block_Builder::build_36$fuel»,enter,Bool.not_true,make_inst_frame,empty,loc,jump,branch,table,term,marked,
      Option.bind_eq_bind,Option.bind_some]
  all_goals
    simp only [installed,Transfer.place,invalid,«$block_invalid_0»,Id.run,pure,loc,term]
    try conv => rhs; rw [← mark_frame]
    rfl


theorem insertion (b : Builder) (ok : Writable b) (d : InstData) (rowOK : LocalRow d)
    (seed : BuildSeeds) :
    Stable (fun k => actualBuild seed k b d #[])
      (fun k => «Builder::build$fuel» k b d #[]) (installed (ensure b) d) := by
  have fits : (ensure b).status.size < 2^64 := by
    unfold ensure
    split
    · apply marked_size
      unfold inserted
      split <;> exact ok.fits
    · exact ok.fits
  obtain ⟨q,run⟩ := ensure_layout b ok seed.status
  obtain ⟨p,mark⟩ := set_status (Transfer.place (ensure b) d) (ensure b).position filledStatus seed.status fits
  refine ⟨max q p + buildDepth,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+buildDepth := ⟨k-buildDepth,by omega⟩
  exact ⟨local_run _ _ _ rowOK seed _ (run (m+buildDepth) (by omega)).1
    (mark (m+buildDepth) (by omega)).1,
    local_fuel _ _ _ rowOK seed _ (run (m+enterDepth) (by omega)).2 (mark (m+1) (by omega)).2⟩

def insertAt (s : ArithmeticSeeds) (k : Nat) :=
  openn (openA (args s.operands k)) (actualBuild s.build k) (openX (checksAt s.checks k))

def commit (b : Builder) (d : InstData) (vals : I) :=
  installed (ensure (withArgs b vals)) (operandRow b d vals)

theorem no_values (b : Builder) (ok : Writable b) (ready : Ready b)
    (small : b.f.vals.size < 2^64) (d : InstData) (rowOK : LocalRow d)
    (vals : I) (bounded : vals.size < 2^64)
    (good : ∀ v ∈ vals.toList, InRange v b.f.vals.size) (s : ArithmeticSeeds) :
    Stable (fun k => insertAt s k b d vals)
      (fun k => «Builder::none$fuel» k b d vals) (commit b d vals) := by
  obtain ⟨q,check⟩ := all_checked s.checks vals b bounded
  have valid := arguments_iff b small vals.toList
  have argsOK : checkedArgs b vals.toList = (true,b) :=
    Prod.ext (valid.1.mpr good) (valid.2 (valid.1.mpr good))
  rw [argsOK] at check
  obtain ⟨p,pack⟩ := pack_exact s.operands b.f vals bounded
  have writable : Writable (withArgs b vals) := ⟨ok.position,ok.openBlock,ok.fits⟩
  have localRow : LocalRow (operandRow b d vals) := ⟨rowOK.jump,rowOK.branch,rowOK.table⟩
  obtain ⟨r,build⟩ := insertion _ writable _ localRow s.build
  refine ⟨max p (max q r) + noneDepth,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+noneDepth := ⟨k-noneDepth,by omega⟩
  dsimp only
  constructor
  · unfold insertAt
    rw [arguments]
    simp only [noResults,no_error _ ready,Bool.not_true,Bool.false_eq_true,↓reduceIte,
      (check (m+noneDepth) (by omega)).1,(pack (m+noneDepth) (by omega)).1]
    exact (build (m+noneDepth) (by omega)).1
  · rw [accepted _ b _ _ (no_error _ ready) _ (check (m+checkDepth) (by omega)).2]
    simp only [(pack m (by omega)).2,Option.bind_eq_bind,Option.bind_some]
    exact (build m (by omega)).2


structure Recorded (b : Builder) (d : InstData) (vals : I) (out : UInt32 × Builder) : Prop where
  args : out.2.f.args = b.f.args ++ vals
  unchanged : out.2.f.vals = b.f.vals
  results : out.2.f.results = b.f.results
  position : out.2.position = b.position
  blocks : out.2.f.blocks.size = b.f.blocks.size
  last : out.2.last = out.1
  index : out.1.toNat = b.f.insts.size
  valid : out.1 ≠ invalid
  count : out.2.f.insts.size = b.f.insts.size+1
  tail : («Func::blk» out.2.f b.position).last = out.1
  data : SameRow (operandRow b d vals) («Func::inst» out.2.f out.1) b.position

theorem record (b : Builder) (d : InstData) (vals : I) (room : Room b vals.size) :
    Recorded b d vals (commit b d vals) := by
  let next := ensure (withArgs b vals)
  have writable : Writable (withArgs b vals) :=
    ⟨room.writable.position,room.writable.openBlock,room.writable.fits⟩
  obtain ⟨_,_,_,results⟩ := ensure_ready _ writable room.ready
  obtain ⟨kept,rows,pos⟩ := ensured (withArgs b vals)
  have size : next.f.insts.size < invalid.toNat := by rw [show next.f.insts = _ from rows]; exact room.insts
  have inside : next.position.toNat < next.f.blocks.size := by
    unfold next
    rw [pos,kept.blocks]
    exact room.inside
  let data := operandRow b d vals
  let out := Transfer.place next data
  have f : (commit b d vals).2.f = out.f := by
    unfold commit installed
    dsimp only
    split
    · exact (mark_fields _ _ _ _).1
    · rfl
  have p : (commit b d vals).2.position = next.position := by
    unfold commit installed
    dsimp only
    split
    · exact (mark_fields _ _ _ _).2.2.1
    · rfl
  have eq : next.position = b.position := pos
  have insts : next.f.insts = b.f.insts := rows
  obtain ⟨intact,idx,fresh,count,tail,read⟩ := read_back next data size inside
  rw [insts] at idx count
  rw [eq] at tail read
  refine ⟨?_,?_,?_,p.trans eq,?_,rfl,idx,fresh,?_,?_,?_⟩
  · rw [f]; exact intact.args.trans kept.args
  · rw [f]; exact intact.vals.trans kept.vals
  · rw [f]
    have r : out.f.results = next.f.results := by
      unfold out Transfer.place
      dsimp only
      let i := («Func::make_inst» next.f data).1
      let g := Transfer.noResults («Func::make_inst» next.f data).2 i
      split <;> exact append_results g i next.position
    exact r.trans results
  · rw [f]; exact intact.blocks.trans kept.blocks
  · rw [f]; exact count
  · rw [f]; exact tail
  · rw [f]; exact read


-- The store and return consume three operand slots in all. Only the
-- intervening status constant allocates a result and an SSA value.
abbrev exitSlots : Nat := 3

structure Space (b : Builder) : Prop extends Room b exitSlots where
  instructions : b.f.insts.size + exitSlots ≤ invalid.toNat
  values : b.f.vals.size + 1 < invalid.toNat
  resultSpace : b.f.results.size + 1 < 2^32

def stored (b : Builder) (x ctx : UInt32) (off : Int32) (flags : UInt32 := mem_trusted) :=
  commit b (storeRow off flags) #[x,ctx]

def coded (b : Builder) (code : Int64) :=
  oneAnswer (builtArgs b (statusRow code) #[] ty_i64.code)

def returned (b : Builder) (v : UInt32) := commit b (row returnCat 0 0) #[v]

theorem after_store (b : Builder) (x ctx : UInt32) (off : Int32)
    (ok : Room b #[x,ctx].size) (flags : UInt32 := mem_trusted) :
    let out := (stored b x ctx off flags).2
    Ready out ∧ Writable out := by
  have w : Writable (withArgs b #[x,ctx]) :=
    ⟨ok.writable.position,ok.writable.openBlock,ok.writable.fits⟩
  obtain ⟨a,c,_,_⟩ := ensure_ready _ w ok.ready
  have term : is_terminator (operandRow b (storeRow off flags) #[x,ctx]).cat = false := rfl
  simp only [stored,commit,installed,term,Bool.false_eq_true,ite_false]
  exact ⟨⟨a.1,a.2⟩,⟨c.position,c.openBlock,c.fits⟩⟩

theorem capacity (b : Builder) (x ctx : UInt32) (off : Int32) (code : Int64) (ok : Space b) :
    let s := (stored b x ctx off).2
    let c := coded s code
    Room b #[x,ctx].size ∧ Room s 0 ∧ Room c.2 #[c.1].size := by
  have a := ok.args
  have i := ok.instructions
  have v := ok.values
  have r := ok.resultSpace
  unfold exitSlots at a i
  have first : Room b #[x,ctx].size :=
    { ok.toRoom with args := by simp; omega }
  have h := record b (storeRow off) #[x,ctx] first
  obtain ⟨ready,writable⟩ := after_store b x ctx off first
  have next : Room (stored b x ctx off).2 0 := by
    unfold stored
    refine ⟨ready,writable,?_,?_,?_,?_,?_⟩
    · rw [h.position,h.blocks]; exact ok.inside
    · rw [h.count]; omega
    · rw [h.unchanged]; exact ok.vals
    · rw [h.args]; simp; omega
    · rw [h.results]; exact ok.results
  have g := typed_one (stored b x ctx off).2 (statusRow code) ty_i64.code #[] next
  dsimp only [coded]
  refine ⟨first,next,g.preserves.ready,g.preserves.writable,?_,?_,?_,?_,?_⟩
  · rw [g.preserves.position,g.preserves.blocks]; exact next.inside
  · rw [g.count,stored,h.count]; omega
  · rw [g.values,Array.size_push,stored,h.unchanged]; exact v
  · rw [g.args,stored,h.args]; simp; omega
  · rw [g.results,Array.size_push,stored,h.results]; exact r


def pipeline (b : Builder) (x ctx : UInt32) (off : Int32) (code : Int64) :=
  let s := stored b x ctx off
  let c := coded s.2 code
  returned c.2 c.1

theorem status_return (seed : ArithmeticSeeds) (b : Builder) (code : Int64)
    (m : Room b 0) (z : Room (coded b code).2 1) :
    let c := coded b code
    Stable (fun k => oneAt seed k b (statusRow code) #[] ty_i64.code)
      (fun k => «Builder::one$fuel» k b (statusRow code) #[] ty_i64.code) c ∧
    Stable (fun k => insertAt seed k c.2 (row returnCat 0 0) #[c.1])
      (fun k => «Builder::none$fuel» k c.2 (row returnCat 0 0) #[c.1]) (returned c.2 c.1) := by
  have width : ∀ {u n}, Room u n → u.f.vals.size < 2^64 :=
    fun h => Nat.lt_trans h.vals (Nat.lt_trans invalid.toNat_lt (by decide))
  have g := typed_one b (statusRow code) ty_i64.code #[] m
  constructor
  · refine single_exact _ m.writable m.ready (width m) _ ⟨?_,?_,?_,rfl⟩ _ _ ?_ ?_ seed
    · exact (by decide : constantCat ≠ jumpCat)
    · exact (by decide : constantCat ≠ brifCat)
    · exact (by decide : constantCat ≠ tableCat)
    · decide
    · simp
  · refine no_values _ z.writable z.ready (width z) _ ⟨?_,?_,?_⟩ _ ?_ ?_ seed
    · decide
    · decide
    · decide
    · simp
    · simp only [coded]
      simpa using g.valid

theorem emission (b : Builder) (x ctx : UInt32) (off : Int32) (code : Int64)
    (ok : Space b) (vx : InRange x b.f.vals.size) (vc : InRange ctx b.f.vals.size)
    (seed : ArithmeticSeeds) :
    let s := stored b x ctx off
    let c := coded s.2 code
    let r := returned c.2 c.1
    Recorded b (storeRow off) #[x,ctx] s ∧
    Generated s.2 (statusRow code) #[] ty_i64.code c ∧
    Recorded c.2 (row returnCat 0 0) #[c.1] r ∧
    Stable (fun k => insertAt seed k b (storeRow off) #[x,ctx])
      (fun k => «Builder::none$fuel» k b (storeRow off) #[x,ctx]) s ∧
    Stable (fun k => oneAt seed k s.2 (statusRow code) #[] ty_i64.code)
      (fun k => «Builder::one$fuel» k s.2 (statusRow code) #[] ty_i64.code) c ∧
    Stable (fun k => insertAt seed k c.2 (row returnCat 0 0) #[c.1])
      (fun k => «Builder::none$fuel» k c.2 (row returnCat 0 0) #[c.1]) r := by
  obtain ⟨a,m,z⟩ := capacity b x ctx off code ok
  have width : ∀ {u n}, Room u n → u.f.vals.size < 2^64 :=
    fun h => Nat.lt_trans h.vals (Nat.lt_trans invalid.toNat_lt (by decide))
  have g := typed_one (stored b x ctx off).2 (statusRow code) ty_i64.code #[] m
  refine ⟨record _ _ _ a,g,record _ _ _ z,?_,status_return seed _ code m z⟩
  · refine no_values _ a.writable a.ready (width a) _ ⟨?_,?_,?_⟩ _ ?_ ?_ seed
    · exact (by decide : storeCat ≠ jumpCat)
    · exact (by decide : storeCat ≠ brifCat)
    · exact (by decide : storeCat ≠ tableCat)
    · simp
    · simp [vx,vc]

theorem emitted_exit (b : SessionBuilder) (ctx : Value) (off : Int32) (code : Int64)
    (kind : UInt64) (v : Value) (dead : Bool) (word : Binding)
    (ok : Space word.2.raw) (vx : InRange word.1.id word.2.raw.f.vals.size)
    (vc : InRange ctx.id word.2.raw.f.vals.size) (seed : ArithmeticSeeds) :
    ∃ bound, ∀ k ≥ bound, Packed k b kind v word → ∀ out,
      Finished k { word.2 with raw := (pipeline word.2.raw word.1.id ctx.id off code).2 } dead out →
      «emit_session_exit$fuel» (k+1) b ctx off code kind v dead = some out := by
  obtain ⟨_,_,_,⟨a,h⟩,⟨m,j⟩,⟨z,l⟩⟩ := emission _ _ _ off code ok vx vc seed
  refine ⟨max a (max m z) + storeDepth,?_⟩
  intro k enough pack out finish
  have le : wrapperDepth ≤ storeDepth := by decide
  apply (raw_exit k b ctx off code kind v dead out (by omega)).mpr
  exact ⟨word,pack,_,_,_,(h (k-storeDepth) (by omega)).2,
    (j (k-wrapperDepth) (by omega)).2,(l (k-wrapperDepth) (by omega)).2,finish⟩

end Resumption.Vesper.Session
