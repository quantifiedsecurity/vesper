namespace Resumption.Vesper.Session
open Transfer ResumeEquations

theorem retains_pipeline (b : Builder) (x ctx : UInt32) (off : Int32) (code : Int64)
    (room : Space b) (j : UInt32) (valid : j.toNat < b.f.insts.size) :
    atInst (pipeline b x ctx off code).2.f j = atInst b.f j := by
  obtain ⟨a,m,z⟩ := capacity b x ctx off code room
  let s := stored b x ctx off
  let c := coded s.2 code
  have st : Recorded b (storeRow off) #[x,ctx] s := record _ _ _ a
  have lit : Generated s.2 (statusRow code) #[] ty_i64.code c := typed_one _ _ _ _ m
  have one : j.toNat < s.2.f.insts.size := by rw [st.count]; omega
  have two : j.toNat < c.2.f.insts.size := by rw [lit.count]; omega
  have first := (retains b (storeRow off) #[x,ctx] ty_i64.code j a.insts valid).1
  have second := (retains s.2 (statusRow code) #[] ty_i64.code j m.insts one).2
  have last := (retains c.2 (row returnCat 0 0) #[c.1] ty_i64.code j z.insts two).1
  exact last.trans (second.trans first)

theorem instance_bits (index : UInt64) :
    UInt64.ofInt (instanceCode index).toInt = index + 1 := by
  unfold instanceCode
  generalize index + 1 = v
  have w := v.toNat_lt
  rw [UInt64.ofInt,Int64.toInt_ofInt,Int.bmod_eq_emod]
  have size : Int64.size = 2^64 := rfl
  rw [size]
  calc
    _ = UInt64.ofNat v.toNat := by
      apply congrArg UInt64.ofNat
      have w' : (v.toNat : Int) % (2^64 : Int) = v.toNat :=
        Int.emod_eq_of_lt (by omega) (by omega)
      split
      · change (((v.toNat : Int) % (2^64 : Int) - 2^64) % 2^64).toNat = _
        rw [Int.sub_emod_right,w',w']
        rfl
      · change (((v.toNat : Int) % (2^64 : Int) - 0) % 2^64).toNat = _
        rw [Int.sub_zero,w',w']
        rfl
    _ = v := by simp

theorem tag_retained (b : Builder) (v ctx : UInt32) (i : UInt32) (f : Func)
    (room : Space b) (inside : i.toNat < b.f.insts.size)
    (out : Builder) (entry : out.f = fresh (pipeline b v ctx failureOffset failureStatus).2.f)
    (space : Room out 0) (last : f = (coded out 0).2.f) :
    atInst f i = atInst b.f i := by
  have h := layout b v ctx failureOffset failureStatus room
  have valid : i.toNat < out.f.insts.size := by
    rw [entry,fresh]
    dsimp only
    rw [h.size]
    omega
  have old : atInst (coded out 0).2.f i = atInst out.f i :=
    (retains out (statusRow 0) #[] ty_i64.code i space.insts valid).2
  rw [last,old,entry]
  have kept := retains_pipeline b v ctx failureOffset failureStatus room i inside
  simp only [atInst,«Func::inst»,«$block_Func::inst_0»,fresh] at kept ⊢
  exact kept

def Reported (b : Builder) (ctx : UInt32) (index : UInt64) (f : Func) : Prop :=
  ∃ i j : UInt32, i.toNat = b.f.insts.size ∧ j.toNat = b.f.insts.size + 1 ∧
    («Func::inst» f i).cat = constantCat ∧ («Func::inst» f i).imm = index + 1 ∧
    («Func::inst» f j).cat = storeCat ∧ («Func::inst» f j).offset = (storeRow failureOffset).offset ∧
    «Func::result» f i 0 = answerId b.f ∧ «Func::arg» f j 0 = answerId b.f ∧ «Func::arg» f j 1 = ctx

theorem status_read (b : Builder) (d : InstData) (f : Func) (i y z : UInt32)
    (fit : b.f.results.size < 2^32)
    (h : SingleRow b d f i)
    (list : f.results = ((b.f.results.push (answerId b.f)).push y).push z) :
    «Func::result» f i 0 = answerId b.f := by
  obtain ⟨_,_,_,_,_,_,u,v,_⟩ := h
  have offset : (w (n32 b.f.results.size.toUInt64) + w 0).toNat = b.f.results.size := by
    rw [show w 0 = 0 by rfl,UInt64.add_zero,widen,Transfer.narrow _ fit]
  have read : inputAt f.results b.f.results.size = answerId b.f := by
    simp [list,inputAt,Array.getElem?_push,show b.f.results.size ≠ b.f.results.size+1+1 by omega]
  simp only [«Func::result»,«$block_Func::result_0»,«$block_Func::result_2»,
    «$block_Func::result_3»,u,v,access_at,offset,read]
  rfl

theorem written_at (b : Builder) (x ctx i : UInt32) (f : Func)
    (ok : Space b)
    (st : SameRow (operandRow b (storeRow failureOffset) #[x,ctx]) («Func::inst» f i) b.position)
    (args : f.args = (b.f.args ++ #[x,ctx]) ++ #[answerId b.f]) :
    «Func::arg» f i 0 = x ∧ «Func::arg» f i 1 = ctx := by
  obtain ⟨_,_,_,_,_,_,s,n,_⟩ := st
  have fit := ok.args
  unfold exitSlots at fit
  have a := argument_at f i 0 b.f.args.size 2 (by omega) s n (by decide)
  have c := argument_at f i 1 b.f.args.size 2 (by omega) s n (by decide)
  rw [args] at a c
  obtain ⟨first,second,_⟩ := pair_at b.f.args x ctx (answerId b.f)
  exact ⟨a.trans first,c.trans second⟩

theorem zero_preserves (b : Builder) (i : UInt32) (room : Room b 0)
    (valid : i.toNat < b.f.insts.size) :
    atInst (coded b 0).2.f i = atInst b.f i :=
  (retains b (statusRow 0) #[] ty_i64.code i room.insts valid).2

theorem final_store (b : Builder) (x ctx : UInt32) (out : Builder) (room : Space b)
    (entry : out.f = fresh (pipeline b x ctx failureOffset failureStatus).2.f)
    (space : Room out 0) :
    let f := (coded out 0).2.f
    ∃ j : UInt32, j.toNat = b.f.insts.size ∧ («Func::inst» f j).cat = storeCat ∧
      («Func::inst» f j).offset = (storeRow failureOffset).offset ∧
      «Func::arg» f j 0 = x ∧ «Func::arg» f j 1 = ctx := by
  have h := layout b x ctx failureOffset failureStatus room
  have table : Layout b x ctx failureOffset failureStatus out.f := by
    rw [entry]
    exact layout_fresh h h.inside
  obtain ⟨i,_,_,ix,_,_,_,st,_⟩ := table.rows
  have valid : i.toNat < out.f.insts.size := by rw [ix,table.size]; unfold exitSlots; omega
  have keep := preserve_store (zero_preserves out i space valid) st
  have gen := typed_one out (statusRow 0) ty_i64.code #[] space
  have args : (coded out 0).2.f.args = (b.f.args ++ #[x,ctx]) ++ #[answerId b.f] := by
    unfold coded
    rw [gen.args,Array.append_empty,table.args]
  exact ⟨i,ix,keep.1,keep.2.2.2.2.2.1,written_at b x ctx i _ room keep args⟩

theorem final_tag (b : Builder) (index : UInt64) (ctx : UInt32) (out : Builder)
    (ok : Capacity b ctx 2)
    (entry : out.f = fresh (pipeline (coded b (instanceCode index)).2
      (coded b (instanceCode index)).1 ctx failureOffset failureStatus).2.f)
    (space : Room out 0) :
    Reported b ctx index (coded out 0).2.f := by
  let t := coded b (instanceCode index)
  obtain ⟨gen,cap⟩ := tag_room b ctx (instanceCode index) ok
  have indexEq : t.2.last.toNat = b.f.insts.size :=
    status_position b (statusRow (instanceCode index)) #[] ty_i64.code ok.space.insts
  have valid : t.2.last.toNat < t.2.f.insts.size := by rw [indexEq,gen.count]; omega
  have prior := tag_retained t.2 t.1 ctx t.2.last (coded out 0).2.f cap.space valid out entry space rfl
  have tag := preserve_status prior gen.data
  have h := layout t.2 t.1 ctx failureOffset failureStatus cap.space
  have zero := typed_one out (statusRow 0) ty_i64.code #[] space
  have results : (coded out 0).2.f.results =
      ((b.f.results.push (answerId b.f)).push (answerId t.2.f)).push (coded out 0).1 := by
    unfold coded
    rw [zero.results,entry,fresh]
    dsimp only
    rw [h.results,gen.results,gen.newId]
  obtain ⟨j,jx,cat,off,x,c⟩ := final_store t.2 t.1 ctx out cap.space entry space
  have id : t.1 = answerId b.f := gen.newId
  rw [id] at x
  refine ⟨t.2.last,j,indexEq,jx.trans gen.count,tag.1,?_,cat,off,
    status_read _ _ _ _ _ _ ok.space.results tag results,x,c⟩
  exact tag.2.2.2.2.2.2.2.2.2.1.trans (instance_bits index)

theorem failure_data (b : SessionBuilder) (ctx : Value) (index : UInt64) :
    (failureBlock b ctx index).2.raw.f =
    fresh (pipeline (coded b.raw (instanceCode index)).2
      (coded b.raw (instanceCode index)).1 ctx.id failureOffset failureStatus).2.f := by
  simp only [failureBlock,completion,ite_true,afterBlock,created,finishedBody,
    packedResult,wordPayload,wide,narrow,literal,bindValue]
  rfl

theorem reported_zero (b : Builder) (ctx : UInt32) (index : UInt64) (out : SessionBuilder)
    (ok : Capacity b ctx 2)
    (entry : out.raw.f = fresh (pipeline (coded b (instanceCode index)).2
      (coded b (instanceCode index)).1 ctx failureOffset failureStatus).2.f)
    (space : Room out.raw 0) :
    Reported b ctx index (literal out 0).2.raw.f := by
  simp only [literal,bindValue]
  exact final_tag b index ctx out.raw ok entry space

theorem failure_reported (seed : ArithmeticSeeds) (base : Declare) (b : SessionBuilder)
    (ctx : Value) (index : UInt64) (ok : Capacity b.raw ctx.id 2) (aligned : Aligned b.raw)
    (size : IndexedStatus b.raw) :
    ∃ bound, ∀ k ≥ bound,
      let result := runFailure seed base k b ctx index
      «session_failure$fuel» (k+2) b ctx index = some result ∧
      Reported b.raw ctx.id index result.2.raw.f := by
  obtain ⟨a,run⟩ := failure_exact seed base b ctx index ok aligned size
  obtain ⟨_,_,_,room⟩ := failure_room seed b ctx index ok aligned size
  refine ⟨a,?_⟩
  intro k h
  obtain ⟨exec,fuel⟩ := run k h
  dsimp only at exec ⊢
  rw [exec]
  exact ⟨fuel,reported_zero b.raw ctx.id index _ ok (failure_data b ctx index) room⟩

end Resumption.Vesper.Session
