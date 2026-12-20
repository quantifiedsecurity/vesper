namespace Resumption.Vesper.Session
open Transfer ResumeEquations

-- Appending a successor can change the old tail's next link. All its
-- remaining data, including result ranges and source location, survives.
def payload (d : InstData) := { d with next := invalid }

def atInst (f : Func) (j : UInt32) := payload («Func::inst» f j)

theorem put_other (f : Func) (i j : UInt32) (d : InstData) (ne : j ≠ i) :
    «Func::inst» («Func::put_inst» f i d).2 j = «Func::inst» f j := by
  have diff : i.toNat ≠ j.toNat := fun h => ne (UInt32.toNat_inj.mp h).symm
  by_cases valid : i.toNat < f.insts.size
  · simp only [«Func::inst»,«$block_Func::inst_0»,«Func::put_inst»,«$block_Func::put_inst_0»,
      widen,Id.run,pure,Array.setIfInBounds,valid,dite_eq_left,Array.getElem?_set_ne valid diff]
  · simp only [«Func::inst»,«$block_Func::inst_0»,«Func::put_inst»,«$block_Func::put_inst_0»,
      widen,Id.run,pure,Array.setIfInBounds,dite_eq_right valid]

theorem link_other (f : Func) (i j old : UInt32) (inBounds : j.toNat < f.insts.size) :
    atInst («Func::put_inst» f old { «Func::inst» f old with next := i }).2 j = atInst f j := by
  unfold atInst
  by_cases hit : j = old
  · subst old
    rw [(put_inst_reads _ _ _ inBounds).1]
    rfl
  · rw [put_other _ _ _ _ hit]

theorem append_other (f : Func) (i id j : UInt32) (inBounds : j.toNat < f.insts.size) (ne : j ≠ i) :
    atInst («Func::append_inst» f i id).2 j = atInst f j := by
  let block := «Func::blk» f id
  let data := { «Func::inst» f i with block := id, prev := block.last, next := invalid }
  let mid := («Func::put_inst» f block.last { «Func::inst» f block.last with next := i }).2
  cases empty : («Func::blk» f id).last == invalid <;>
    simp only [invalid,«$block_invalid_0»,Id.run,pure] at empty <;>
    simp only [«Func::append_inst»,«$block_Func::append_inst_0»,empty]
  · have keep := congrArg payload (put_other mid i j data ne)
    exact keep.trans (link_other f i j block.last inBounds)
  · exact congrArg payload (put_other f i j data ne)

theorem make_other (f : Func) (d : InstData) (j : UInt32) (valid : j.toNat < f.insts.size) :
    «Func::inst» («Func::make_inst» f d).2 j = «Func::inst» f j := by
  have rows : («Func::make_inst» f d).2.insts = f.insts.push d := rfl
  simp only [«Func::inst»,«$block_Func::inst_0»,widen,rows,Array.getElem?_push,ite_eq_right (Nat.ne_of_lt valid)]


theorem append_payload (b : Builder) (f : Func) (i j : UInt32)
    (valid : j.toNat < f.insts.size) (ne : j ≠ i) :
    let mid := («Func::append_inst» f i b.position).2
    let done := if b.srcloc != invalid then («Func::set_srcloc» mid i b.srcloc).2 else mid
    atInst done j = atInst f j := by
  have app := append_other f i b.position j valid ne
  dsimp only
  split
  · exact (congrArg payload (put_other _ i j _ ne)).trans app
  · exact app

theorem previous (b : Builder) (d : InstData) (ty j : UInt32)
    (small : b.f.insts.size < invalid.toNat) (valid : j.toNat < b.f.insts.size) :
    atInst (Transfer.place b d).f j = atInst b.f j ∧
    atInst (builtOne b d ty).2.f j = atInst b.f j := by
  let i := («Func::make_inst» b.f d).1
  let f := («Func::make_inst» b.f d).2
  have fresh : i.toNat = b.f.insts.size := Transfer.narrow _ (Nat.lt_trans small invalid.toNat_lt)
  have size : f.insts.size = b.f.insts.size + 1 := Array.size_push _
  have inside : i.toNat < f.insts.size := by omega
  have ne : j ≠ i := fun h => by rw [h] at valid; omega
  have prior := make_other b.f d j valid
  have one : (singleResult f i ty).insts.size = f.insts.size :=
    (put_inst_reads (newResult f i ty) i
      { «Func::inst» f i with r0 := n32 f.results.size.toUInt64, rn := 1 } inside).2
  have zero : (Transfer.noResults f i).insts.size = f.insts.size :=
    (put_inst_reads f i { «Func::inst» f i with r0 := n32 f.results.size.toUInt64, rn := 0 } inside).2
  constructor
  · refine (append_payload b (Transfer.noResults f i) i j (by omega) ne).trans ?_
    exact congrArg payload ((put_other f i j _ ne).trans prior)
  · refine (append_payload b (singleResult f i ty) i j (by omega) ne).trans ?_
    exact congrArg payload ((put_other (newResult f i ty) i j _ ne).trans prior)

theorem retains (b : Builder) (d : InstData) (vals : I) (ty j : UInt32)
    (small : b.f.insts.size < invalid.toNat) (valid : j.toNat < b.f.insts.size) :
    atInst (commit b d vals).2.f j = atInst b.f j ∧
    atInst (oneAnswer (builtArgs b d vals ty)).2.f j = atInst b.f j := by
  let next := ensure (withArgs b vals)
  have rows : next.f.insts = b.f.insts := (ensured (withArgs b vals)).2.1
  have prior : atInst next.f j = atInst b.f j := by
    simp only [atInst,«Func::inst»,«$block_Func::inst_0»,rows]
  have kept := previous next (operandRow b d vals) ty j (by rw [rows]; exact small) (by rw [rows]; exact valid)
  refine ⟨?_,kept.2.trans prior⟩
  have eq : (commit b d vals).2.f = (Transfer.place next (operandRow b d vals)).f := by
    unfold commit installed
    dsimp only
    split
    · exact (mark_fields _ _ _ _).1
    · rfl
  rw [eq]
  exact kept.1.trans prior


theorem status_position (b : Builder) (d : InstData) (vals : I) (ty : UInt32)
    (small : b.f.insts.size < invalid.toNat) :
    (oneAnswer (builtArgs b d vals ty)).2.last.toNat = b.f.insts.size := by
  let next := ensure (withArgs b vals)
  have rows : next.f.insts = b.f.insts := (ensured (withArgs b vals)).2.1
  change (freshInst next.f).toNat = _
  rw [freshInst,rows]
  exact Transfer.narrow _ (Nat.lt_trans small invalid.toNat_lt)

-- Observe all three instructions in one final table. In particular,
-- the store is read after both the status and return have been linked.
structure Layout (b : Builder) (x ctx : UInt32) (off : Int32) (code : Int64) (f : Func) : Prop where
  inside : b.position.toNat < f.blocks.size
  size : f.insts.size = b.f.insts.size + exitSlots
  args : f.args = (b.f.args ++ #[x,ctx]) ++ #[answerId b.f]
  results : f.results = b.f.results.push (answerId b.f)
  rows : ∃ store status ret : UInt32,
    store.toNat = b.f.insts.size ∧ status.toNat = b.f.insts.size + 1 ∧
    ret.toNat = b.f.insts.size + 2 ∧ («Func::blk» f b.position).last = ret ∧
    SameRow (operandRow b (storeRow off) #[x,ctx]) («Func::inst» f store) b.position ∧
    SingleRow (stored b x ctx off).2 (operandRow (stored b x ctx off).2 (statusRow code) #[]) f status ∧
    SameRow (operandRow (coded (stored b x ctx off).2 code).2 (row returnCat 0 0) #[answerId b.f])
      («Func::inst» f ret) b.position

theorem preserve_store {f g : Func} {i block : UInt32} {d : InstData}
    (same : atInst g i = atInst f i) (row : SameRow d («Func::inst» f i) block) :
    SameRow d («Func::inst» g i) block := by
  have eq : «Func::inst» g i = { atInst f i with next := («Func::inst» g i).next } := by
    rw [← same]; rfl
  rw [eq]
  exact row

theorem preserve_status {b : Builder} {f g : Func} {i : UInt32} {d : InstData}
    (same : atInst g i = atInst f i) (row : SingleRow b d f i) : SingleRow b d g i := by
  have eq : «Func::inst» g i = { atInst f i with next := («Func::inst» g i).next } := by
    rw [← same]; rfl
  unfold SingleRow
  rw [eq]
  exact row

theorem layout (b : Builder) (x ctx : UInt32) (off : Int32) (code : Int64) (ok : Space b) :
    Layout b x ctx off code (pipeline b x ctx off code).2.f := by
  obtain ⟨a,m,z⟩ := capacity b x ctx off code ok
  let s := stored b x ctx off
  let c := coded s.2 code
  let r := returned c.2 c.1
  have st : Recorded b (storeRow off) #[x,ctx] s := record _ _ _ a
  have lit : Generated s.2 (statusRow code) #[] ty_i64.code c := typed_one _ _ _ _ m
  have ret : Recorded c.2 (row returnCat 0 0) #[c.1] r := record _ _ _ z
  have id : c.1 = answerId b.f := by rw [lit.newId,answerId,st.unchanged]; rfl
  have index : c.2.last.toNat = s.2.f.insts.size := status_position _ _ _ _ m.insts
  have first : s.1.toNat < s.2.f.insts.size := by rw [st.index,st.count]; omega
  have second : c.2.last.toNat < c.2.f.insts.size := by rw [index,lit.count]; omega
  have old : s.1.toNat < c.2.f.insts.size := by rw [lit.count]; omega
  have kept : atInst c.2.f s.1 = atInst s.2.f s.1 :=
    (retains s.2 (statusRow code) #[] ty_i64.code _ m.insts first).2
  have last (j : UInt32) (valid : j.toNat < c.2.f.insts.size) :
      atInst r.2.f j = atInst c.2.f j :=
    (retains c.2 (row returnCat 0 0) #[c.1] ty_i64.code j z.insts valid).1
  have store : atInst r.2.f s.1 = atInst s.2.f s.1 := (last _ old).trans kept
  have value := last _ second
  have pos := lit.preserves.position.trans st.position
  change Layout b x ctx off code r.2.f
  refine ⟨?_,?_,?_,?_,s.1,c.2.last,r.1,st.index,?_,?_,?_,?_,?_,?_⟩
  · rw [ret.blocks,lit.preserves.blocks,st.blocks]; exact ok.inside
  · rw [ret.count,lit.count,st.count]; rfl
  · rw [ret.args,lit.args,st.args,id]; simp
  · rw [ret.results,lit.results,st.results,id]
  · rw [index,st.count]
  · rw [ret.index,lit.count,st.count]
  · rw [← pos]; exact ret.tail
  · exact preserve_store store st.data
  · exact preserve_status value lit.data
  · have p := ret.data
    rw [pos,id] at p
    exact p


theorem layout_fresh {b : Builder} {x ctx : UInt32} {off : Int32} {code : Int64} {f : Func}
    (h : Layout b x ctx off code f) (inside : b.position.toNat < f.blocks.size) :
    Layout b x ctx off code (fresh f) := by
  have eq : «Func::blk» (fresh f) b.position = «Func::blk» f b.position := by
    simp only [«Func::blk»,«$block_Func::blk_0»,widen,fresh,Array.getElem?_push,
      ite_eq_right (Nat.ne_of_lt inside)]
  obtain ⟨i,j,k,s,c,r,last,store,status,ret⟩ := h.rows
  refine ⟨?_,h.size,h.args,h.results,i,j,k,s,c,r,?_,store,status,ret⟩
  · simp only [fresh,Array.size_push]; omega
  · rw [eq]; exact last

theorem final_table (b : Builder) (x ctx : UInt32) (off : Int32) (code : Int64) (ok : Space b)
    (dead : Bool) :
    let f := (pipeline b x ctx off code).2.f
    Layout b x ctx off code (if dead then fresh f else f) := by
  have table := layout b x ctx off code ok
  cases dead
  · exact table
  · exact layout_fresh table table.inside


theorem exit_rows (seed : ArithmeticSeeds) (base : Declare) (b : SessionBuilder) (ctx : Value)
    (off : Int32) (code : Int64) (kind : UInt64) (v : Value) (dead : Bool)
    (ok : Capacity b.raw ctx.id (conversions kind)) (valid : InRange v.id b.raw.f.vals.size)
    (fresh : dead = true → Aligned b.raw) :
    let word := packedResult b kind v
    ∃ bound, ∀ k ≥ bound,
      let out := runExit seed base k b ctx off code kind v dead
      «emit_session_exit$fuel» (k+1) b ctx off code kind v dead = some out ∧
      Layout word.2.raw word.1.id ctx.id off code out.2.raw.f := by
  obtain ⟨a,run⟩ := exit_exact seed base b ctx off code kind v dead ok valid fresh
  have room := (pack_result seed b ctx kind v ok valid).1
  have h := final_table _ (packedResult b kind v).1.id ctx.id off code room dead
  refine ⟨a,?_⟩
  intro k enough
  obtain ⟨exec,fuel⟩ := run k enough
  dsimp only at exec ⊢
  rw [exec]
  refine ⟨fuel,?_⟩
  cases dead <;> exact h

theorem argument_at (f : Func) (i k : UInt32) (start len : Nat) (fit : start + len < 2^32)
    (base : («Func::inst» f i).a0 = n32 start.toUInt64)
    (count : («Func::inst» f i).an = n32 len.toUInt64)
    (valid : k.toNat < len) :
    «Func::arg» f i k = inputAt f.args (start + k.toNat) := by
  have smaller : ¬k ≥ («Func::inst» f i).an := by
    rw [count,GE.ge,UInt32.le_iff_toNat_le,Transfer.narrow _ (by omega)]
    omega
  have offset : (w («Func::inst» f i).a0 + w k).toNat = start + k.toNat := by
    rw [base,UInt64.toNat_add,widen,widen,Transfer.narrow _ (by omega),Nat.mod_eq_of_lt (by omega)]
  simp only [«Func::arg»,«$block_Func::arg_0»,«$block_Func::arg_2»,«$block_Func::arg_3»,
    decide_eq_false smaller,access_at,offset,inputAt]
  rfl

theorem pair_at (a : I) (x ctx status : UInt32) :
    let allArgs := (a ++ #[x,ctx]) ++ #[status]
    inputAt allArgs (a.size + (0 : UInt32).toNat) = x ∧
    inputAt allArgs (a.size + (1 : UInt32).toNat) = ctx ∧
    inputAt allArgs (a.size + 2 + (0 : UInt32).toNat) = status := by
  have first : a.size + (0 : UInt32).toNat < (a ++ #[x,ctx]).size := by simp
  have second : a.size + (1 : UInt32).toNat < (a ++ #[x,ctx]).size := by simp
  have third : (a ++ #[x,ctx]).size ≤ a.size + 2 + (0 : UInt32).toNat := by simp
  dsimp only [inputAt]
  rw [Array.getElem?_append_left first,Array.getElem?_append_left second,
    Array.getElem?_append_right third,Array.getElem?_append_right (Nat.le_add_right _ _),
    Array.getElem?_append_right (Nat.le_add_right _ _),Nat.add_sub_cancel_left,Nat.add_sub_cancel_left,
    Array.size_append,show #[x,ctx].size = 2 from rfl,Nat.add_sub_cancel_left]
  exact ⟨rfl,rfl,rfl⟩

def Observed (b : Builder) (x ctx : UInt32) (off : Int32) (code : Int64) (f : Func) : Prop :=
    ∃ i j k : UInt32, i.toNat = b.f.insts.size ∧ j.toNat = b.f.insts.size + 1 ∧
      k.toNat = b.f.insts.size + 2 ∧ («Func::inst» f i).cat = storeCat ∧
      («Func::inst» f i).flags = mem_trusted ∧ («Func::inst» f i).offset = (storeRow off).offset ∧
      («Func::inst» f j).cat = constantCat ∧ («Func::inst» f j).imm = UInt64.ofInt code.toInt ∧
      («Func::inst» f k).cat = returnCat ∧ «Func::arg» f i 0 = x ∧ «Func::arg» f i 1 = ctx ∧
      «Func::result» f j 0 = answerId b.f ∧ «Func::arg» f k 0 = answerId b.f ∧
      («Func::blk» f b.position).last = k

theorem exit_operands (b : Builder) (x ctx : UInt32) (off : Int32) (code : Int64)
    (ok : Space b) (f : Func) (h : Layout b x ctx off code f) :
    Observed b x ctx off code f := by
  obtain ⟨i,j,k,ix,jx,kx,last,store,status,ret⟩ := h.rows
  obtain ⟨storeCatEq,_,_,_,flags,offsetEq,s,n,_⟩ := store
  obtain ⟨returnCatEq,_,_,_,_,_,q,m,_⟩ := ret
  obtain ⟨constant,_,_,_,_,_,u,v,_,immediate,_⟩ := status
  obtain ⟨a,budget,_⟩ := capacity b x ctx off code ok
  have st := record b (storeRow off) #[x,ctx] a
  have lit := typed_one (stored b x ctx off).2 (statusRow code) ty_i64.code #[] budget
  have length : (coded (stored b x ctx off).2 code).2.f.args.size = b.f.args.size + 2 := by
    rw [coded,lit.args,stored,st.args]; simp
  change («Func::inst» f k).a0 = n32 (coded (stored b x ctx off).2 code).2.f.args.size.toUInt64 at q
  rw [length] at q
  have fit := ok.args
  unfold exitSlots at fit
  have z := argument_at f i 0 b.f.args.size 2 (by omega) s n (by decide)
  have o := argument_at f i 1 b.f.args.size 2 (by omega) s n (by decide)
  have r := argument_at f k 0 (b.f.args.size+2) 1 fit q m (by decide)
  rw [h.args] at z o r
  obtain ⟨first,second,third⟩ := pair_at b.f.args x ctx (answerId b.f)
  refine ⟨i,j,k,ix,jx,kx,storeCatEq,flags,offsetEq,constant,immediate,returnCatEq,
    z.trans first,o.trans second,?_,r.trans third,last⟩
  rw [stored,st.results] at u
  have offset : (w (n32 b.f.results.size.toUInt64) + w 0).toNat = b.f.results.size := by
    rw [show w 0 = 0 by rfl,UInt64.add_zero,widen,Transfer.narrow _ ok.results]
  simp only [«Func::result»,«$block_Func::result_0»,«$block_Func::result_2»,
    «$block_Func::result_3»,u,v,h.results,access_at,offset,new_read]
  rfl

theorem observed_exit (seed : ArithmeticSeeds) (base : Declare) (b : SessionBuilder)
    (ctx : Value) (off : Int32) (code : Int64) (kind : UInt64) (v : Value) (dead : Bool)
    (ok : Capacity b.raw ctx.id (conversions kind)) (valid : InRange v.id b.raw.f.vals.size)
    (fresh : dead = true → Aligned b.raw) :
    let word := packedResult b kind v
    ∃ bound, ∀ k ≥ bound,
      let out := runExit seed base k b ctx off code kind v dead
      «emit_session_exit$fuel» (k+1) b ctx off code kind v dead = some out ∧
      Observed word.2.raw word.1.id ctx.id off code out.2.raw.f := by
  have room := (pack_result seed b ctx kind v ok valid).1
  obtain ⟨a,run⟩ := exit_rows seed base b ctx off code kind v dead ok valid fresh
  exact ⟨a,fun k h => ⟨(run k h).1,exit_operands _ _ _ _ _ room _ (run k h).2⟩⟩

end Resumption.Vesper.Session
