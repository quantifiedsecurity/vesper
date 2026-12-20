namespace Resumption.Vesper.Session
open Transfer ResumeEquations

def IndexedStatus (b : Builder) := b.status.size ≤ b.f.blocks.size

theorem status_bound (b : Builder) (n : Nat) (inside : b.position.toNat < n)
    (ok : b.status.size ≤ n) :
    (ensure b).status.size ≤ n ∧ (ensure b).position.toNat < n := by
  have size : (inserted b).status.size = b.status.size := by unfold inserted; split <;> rfl
  have loc : (inserted b).position = b.position := by unfold inserted; split <;> rfl
  unfold ensure
  split
  · unfold markAt
    obtain ⟨_,_,p,_,s⟩ := mark_fields (inserted b) b.position partialStatus
      (b.position.toNat + 1 - (inserted b).status.size)
    rw [p,loc,s,size]
    omega
  · exact ⟨ok,inside⟩

theorem status_commit (b : Builder) (d : InstData) (vals : I)
    (room : Room b vals.size) (ok : IndexedStatus b) :
    IndexedStatus (commit b d vals).2 := by
  have recd := record b d vals room
  unfold IndexedStatus
  rw [recd.blocks]
  let next := ensure (withArgs b vals)
  obtain ⟨size,inside⟩ := status_bound (withArgs b vals) b.f.blocks.size room.inside ok
  let out := Transfer.place next (operandRow b d vals)
  have small : out.status.size ≤ b.f.blocks.size := size
  have pos : next.position.toNat < b.f.blocks.size := inside
  unfold commit installed
  dsimp only
  split
  · change (markAt out next.position filledStatus).status.size ≤ _
    unfold markAt
    rw [(mark_fields _ _ _ _).2.2.2.2]
    omega
  · exact small

theorem status_code (b : Builder) (code : Int64) (room : Room b 0) (ok : IndexedStatus b) :
    IndexedStatus (coded b code).2 := by
  have h := typed_one b (statusRow code) ty_i64.code #[] room
  unfold IndexedStatus coded
  rw [h.preserves.blocks]
  exact (status_bound (withArgs b #[]) b.f.blocks.size room.inside ok).1

theorem status_pipeline (b : Builder) (x ctx : UInt32) (off : Int32) (code : Int64)
    (room : Space b) (ok : IndexedStatus b) :
    IndexedStatus (pipeline b x ctx off code).2 := by
  obtain ⟨a,m,z⟩ := capacity b x ctx off code room
  have h := status_commit b (storeRow off) #[x,ctx] a ok
  exact status_commit _ (row returnCat 0 0) _ z (status_code _ code m h)

theorem writable_fresh (b : SessionBuilder) (ok : Aligned b.raw) (size : IndexedStatus b.raw) :
    Writable (afterBlock b).2.raw ∧
      (afterBlock b).2.raw.position.toNat < (afterBlock b).2.raw.f.blocks.size := by
  have fit := ok.fits
  have width := invalid.toNat_lt
  have id : (blockId b.raw.f).toNat = b.raw.f.blocks.size := Transfer.narrow _ (by omega)
  unfold IndexedStatus at size
  refine ⟨⟨?_,?_,?_⟩,?_⟩
  · change blockId b.raw.f ≠ invalid
    intro h
    rw [h] at id
    omega
  · change «Builder::is_filled» { created b.raw with position := blockId b.raw.f } (blockId b.raw.f) = false
    simp only [«Builder::is_filled»,«$block_Builder::is_filled_0»,«Builder::status_of»,
      «$block_Builder::status_of_0»,widen,id,created,Array.getElem?_eq_none size]
    rfl
  · exact Nat.lt_of_le_of_lt size (Nat.lt_trans fit (Nat.lt_trans width (by decide)))
  · change (blockId b.raw.f).toNat < (b.raw.f.blocks.push no_block).size
    rw [id,Array.size_push]
    omega


abbrev failureOffset : Int32 := 160
abbrev failureStatus : Int64 := 1
abbrev wordPayload : UInt64 := 0

def instanceCode (index : UInt64) := Int64.ofInt (Int.ofNat (index + 1).toNat)

def literal (b : SessionBuilder) (value : Int64) := bindValue b (coded b.raw value)

def failureBlock (b : SessionBuilder) (ctx : Value) (index : UInt64) : Placement :=
  let tag := literal b (instanceCode index)
  completion (finishedBody tag.2 ctx failureOffset failureStatus wordPayload tag.1) true

theorem tag_room (b : Builder) (ctx : UInt32) (value : Int64) (ok : Capacity b ctx 2) :
    let tag := coded b value
    Generated b (statusRow value) #[] ty_i64.code tag ∧ Capacity tag.2 ctx 1 := by
  have room : Room b 0 := { ok.space.toRoom with args := by have := ok.args; omega }
  have h := typed_one b (statusRow value) ty_i64.code #[] room
  dsimp only [coded]
  refine ⟨h,h.preserves.ready,h.preserves.writable,?_,?_,?_,?_,?_,?_⟩
  · rw [h.preserves.position,h.preserves.blocks]; exact ok.inside
  · rw [h.values,Array.size_push]; exact ⟨ok.context.1,Nat.lt_succ_of_lt ok.context.2⟩
  · rw [h.count]; have := ok.insts; omega
  · rw [h.args,Array.append_empty]; have := ok.args; omega
  · rw [h.values,Array.size_push]; have := ok.vals; omega
  · rw [h.results,Array.size_push]; have := ok.results; omega

theorem slack {b : Builder} {ctx : UInt32} (ok : Capacity b ctx 1) :
    Capacity b ctx (conversions wordPayload) := by
  rw [show conversions wordPayload = 0 from rfl]
  obtain ⟨r,w,p,c,i,a,l,s⟩ := ok
  exact ⟨r,w,p,c,by omega,by omega,by omega,by omega⟩

structure Remainder (b : Builder) : Prop where
  insts : b.f.insts.size < invalid.toNat
  vals : b.f.vals.size < invalid.toNat
  args : b.f.args.size + 0 < 2^32
  results : b.f.results.size < 2^32

theorem after_room (b : SessionBuilder) (ready : Ready b.raw) (align : Aligned b.raw)
    (good : IndexedStatus b.raw) (spare : Remainder b.raw) : Room (afterBlock b).2.raw 0 := by
  obtain ⟨writable,inside⟩ := writable_fresh b align good
  exact ⟨ready,writable,inside,spare.insts,spare.vals,spare.args,spare.results⟩

theorem return_room (b : Builder) (v : UInt32) (room : Room b 1) :
    (returned b v).2.f.vals.size < invalid.toNat := by
  have last := record b (row returnCat 0 0) #[v] room
  unfold returned
  rw [last.unchanged]
  exact room.vals

theorem spare_room (b : Builder) (ctx v : UInt32) (ok : Capacity b ctx 1) :
    Remainder (pipeline b v ctx failureOffset failureStatus).2 := by
  have room := ok.space
  have h := layout b v ctx failureOffset failureStatus room
  obtain ⟨a,m,z⟩ := capacity b v ctx failureOffset failureStatus room
  constructor
  · rw [h.size]; have := ok.insts; omega
  · unfold pipeline
    dsimp only
    exact return_room _ _ z
  · rw [h.args]; have := ok.args; unfold exitSlots at this; simp; omega
  · rw [h.results,Array.size_push]; have := ok.results; omega

theorem zero_room (seed : ArithmeticSeeds) (b : SessionBuilder) (ctx v : Value)
    (ok : Capacity b.raw ctx.id 1) (valid : InRange v.id b.raw.f.vals.size)
    (aligned : Aligned b.raw) (size : IndexedStatus b.raw) :
    let done := finishedBody b ctx failureOffset failureStatus wordPayload v
    Room (afterBlock done).2.raw 0 := by
  have room := ok.space
  have cap := slack ok
  obtain ⟨ready,align⟩ := body_aligned seed b ctx failureOffset failureStatus wordPayload v cap valid aligned
  let done := finishedBody b ctx failureOffset failureStatus wordPayload v
  have good : IndexedStatus done.raw := status_pipeline b.raw v.id ctx.id failureOffset failureStatus room size
  exact after_room done ready align good (spare_room b.raw ctx.id v.id ok)

theorem failure_room (seed : ArithmeticSeeds) (b : SessionBuilder) (ctx : Value) (index : UInt64)
    (ok : Capacity b.raw ctx.id 2) (aligned : Aligned b.raw) (size : IndexedStatus b.raw) :
    let tag := literal b (instanceCode index)
    Capacity tag.2.raw ctx.id (conversions wordPayload) ∧ InRange tag.1.id tag.2.raw.f.vals.size ∧
      Aligned tag.2.raw ∧ Room (failureBlock b ctx index).2.raw 0 := by
  obtain ⟨h,room⟩ := tag_room b.raw ctx.id (instanceCode index) ok
  have fresh := aligned.extend h.preserves
  have a : Room b.raw 0 := { ok.space.toRoom with args := by have := ok.args; omega }
  have good := status_code b.raw (instanceCode index) a size
  let tag := literal b (instanceCode index)
  exact ⟨slack room,h.valid,fresh,zero_room seed tag.2 ctx tag.1 room h.valid fresh good⟩

theorem literal_exact (seed : ArithmeticSeeds) (base : Declare) (b : SessionBuilder) (value : Int64)
    (room : Room b.raw 0) :
    Stable (fun k => (nativeAt seed base k).calls.lit b ty_i64 value)
      (fun k => «ins_iconst$fuel» k b ty_i64 value) (literal b value) := by
  have width := Nat.lt_trans room.vals (Nat.lt_trans invalid.toNat_lt (by decide : 2^32 < 2^64))
  have direct : Straight (statusRow value) := ⟨(by decide : constantCat ≠ jumpCat),
    (by decide : constantCat ≠ brifCat),(by decide : constantCat ≠ tableCat),rfl⟩
  obtain ⟨a,run⟩ := single_exact b.raw room.writable room.ready width (statusRow value) direct
    ty_i64.code #[] (by decide) (by simp) seed
  refine ⟨a + wrapperDepth,?_⟩
  intro k h
  constructor
  · exact congrArg (bindValue b) (run k (by omega)).1
  · dsimp only
    rw [show k = k - wrapperDepth + wrapperDepth by omega,status_path]
    simp only [(run (k-wrapperDepth) (by omega)).2]
    rfl

def runFailure (seed : ArithmeticSeeds) (base : Declare) (k : Nat) :=
  openFailure (nativeAt seed base k).calls.lit (runExit seed base k)

theorem failure_calls (lit : SessionBuilder → Ty → Int64 → Binding)
    (exit : SessionBuilder → Value → Int32 → Int64 → UInt64 → Value → Bool → Placement)
    (b : SessionBuilder) (ctx : Value) (index : UInt64) :
    openFailure lit exit b ctx index =
      let tag := rawResult b (lit b ty_i64 (instanceCode index))
      let out := rawResult tag.2 (exit tag.2 ctx failureOffset failureStatus wordPayload tag.1 true)
      rawResult out.2 (lit out.2 ty_i64 0) := rfl

theorem raw_chain {b c d : SessionBuilder} (one : { b with raw := c.raw } = c)
    (two : { c with raw := d.raw } = d) : { b with raw := d.raw } = d :=
  (congrArg (fun p : SessionBuilder => { p with raw := d.raw }) one).trans two

private theorem exit_frame {k : Nat} {b : SessionBuilder} {ctx : Value} {off : Int32} {code : Int64}
    {kind : UInt64} {v : Value} {dead : Bool} {out : Placement}
    (run : «emit_session_exit$fuel» k b ctx off code kind v dead = some out) :
    { b with raw := out.2.raw } = out.2 := by
  cases k with
  | zero => cases run
  | succ k =>
    cases dead <;> by_cases wh : (kind == wide) = true <;> by_cases nh : (kind == narrow) = true <;>
      simp only [wide,narrow] at wh nh <;>
      simp only [«emit_session_exit$fuel», wh, nh, ↓reduceIte, Bool.false_eq_true, Option.bind_eq_bind,
        Option.bind_eq_some_iff, Option.pure_def, Option.some.injEq] at run <;>
      grind

theorem failure_path (k : Nat) (b : SessionBuilder) (ctx : Value) (index : UInt64)
    (tag : Binding) (out : Placement) (result : Binding)
    (first : «ins_iconst$fuel» k b ty_i64 (instanceCode index) = some tag)
    (exit : «emit_session_exit$fuel» k tag.2 ctx failureOffset failureStatus wordPayload tag.1 true = some out)
    (last : «ins_iconst$fuel» k out.2 ty_i64 0 = some result) :
    «session_failure$fuel» (k+2) b ctx index = some result := by
  have fst := ins_iconst_frame _ _ _ _ _ first
  have mid := raw_chain fst (exit_frame exit)
  have endLit := raw_chain mid (ins_iconst_frame _ _ _ _ _ last)
  unfold instanceCode at first
  unfold failureOffset failureStatus wordPayload at exit
  simp only [«session_failure$fuel»,«$block_session_failure_0$fuel»,first,fst,exit,mid,last,endLit,
    Option.bind_eq_bind,Option.bind_some,Option.pure_def]

theorem failure_exact (seed : ArithmeticSeeds) (base : Declare) (b : SessionBuilder)
    (ctx : Value) (index : UInt64) (ok : Capacity b.raw ctx.id 2) (aligned : Aligned b.raw)
    (size : IndexedStatus b.raw) :
    Stable (fun k => runFailure seed base k b ctx index)
      (fun k => «session_failure$fuel» (k+2) b ctx index)
      (literal (failureBlock b ctx index).2 0) := by
  have room : Room b.raw 0 := { ok.space.toRoom with args := by have := ok.args; omega }
  obtain ⟨a,first⟩ := literal_exact seed base b (instanceCode index) room
  obtain ⟨cap,valid,fresh,z⟩ := failure_room seed b ctx index ok aligned size
  let tag := literal b (instanceCode index)
  obtain ⟨d,exit⟩ := exit_exact seed base tag.2 ctx failureOffset failureStatus wordPayload tag.1 true
    cap valid (fun _ => fresh)
  obtain ⟨e,last⟩ := literal_exact seed base (failureBlock b ctx index).2 0 z
  refine ⟨max a (max (d+1) e),?_⟩
  intro k enough
  have mid : runExit seed base k tag.2 ctx failureOffset failureStatus wordPayload tag.1 true =
      failureBlock b ctx index := (exit k (by omega)).1
  constructor
  · unfold runFailure
    dsimp only
    have lit := (first k (by omega)).1
    have endLit := (last k (by omega)).1
    dsimp only at lit endLit
    simp only [tag] at mid
    refine (failure_calls (nativeAt seed base k).calls.lit (runExit seed base k) b ctx index).trans ?_
    have tagged : rawResult b (literal b (instanceCode index)) = tag := rfl
    have done : rawResult tag.2 (failureBlock b ctx index) = failureBlock b ctx index := rfl
    simp only [tag] at tagged done
    simp only [lit,tagged,mid,done,endLit]
    rfl
  · refine failure_path k b ctx index tag (failureBlock b ctx index) _
      (first k (by omega)).2 ?_ (last k (by omega)).2
    obtain ⟨n,rfl⟩ : ∃ n, k = n+1 := ⟨k-1,by omega⟩
    exact (exit n (by omega)).2

end Resumption.Vesper.Session
