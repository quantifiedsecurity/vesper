namespace Resumption.Vesper.Session
open Transfer ResumeEquations

def Available (b : Builder) (target : UInt32) := b.status[target.toNat]? ≠ some filledStatus

theorem different_mark (b : Builder) (target id what : UInt32) (n : Nat)
    (ok : Available b target) (ne : target ≠ id) : Available (mark b id what n) target := by
  have distinct : target.toNat ≠ id.toNat := fun h => ne (UInt32.toNat.inj h)
  induction n generalizing b with
  | zero =>
    unfold Available at *
    simp only [mark,Array.setIfInBounds]
    split
    · simpa [Array.getElem?_set,distinct,Ne.symm distinct] using ok
    · exact ok
  | succ n ih =>
    rw [mark]
    apply ih
    unfold Available at *
    simp only [extraStatus,Array.getElem?_push]
    split
    · decide
    · exact ok

theorem other_status (b : Builder) (target : UInt32) (ok : Available b target)
    (ne : target ≠ b.position) : Available (ensure b) target := by
  unfold ensure
  split
  · apply different_mark _ _ _ _ _ _ ne
    unfold inserted
    split <;> exact ok
  · exact ok

theorem open_target (b : Builder) (target : UInt32) (ok : Available b target) :
    «Builder::is_filled» b target = false := by
  unfold Available at ok
  simp only [«Builder::is_filled»,«$block_Builder::is_filled_0»,«Builder::status_of»,
    «$block_Builder::status_of_0»,widen]
  cases h : b.status[target.toNat]? with
  | none => rfl
  | some v =>
    have ne : v ≠ filledStatus := by intro he; rw [he] at h; exact ok h
    change (v == filledStatus) = false
    exact beq_eq_false_iff_ne.mpr ne

structure Target (b : Builder) (id : UInt32) : Prop where
  aligned : Aligned b
  indexed : IndexedStatus b
  inside : InRange id b.f.blocks.size
  other : id ≠ b.position
  openSlot : Available b id

theorem target_single (b : Builder) (id : UInt32) (d : InstData) (vals : I) (ty : UInt32)
    (room : Room b vals.size) (t : Target b id) :
    Target (oneAnswer (builtArgs b d vals ty)).2 id := by
  have h := typed_one b d ty vals room
  refine ⟨t.aligned.extend h.preserves,?_,?_,?_,?_⟩
  · unfold IndexedStatus
    rw [h.preserves.blocks]
    exact (status_bound (withArgs b vals) b.f.blocks.size room.inside t.indexed).1
  · rw [h.preserves.blocks]; exact t.inside
  · rw [h.preserves.position]; exact t.other
  · exact other_status (withArgs b vals) id t.openSlot t.other

theorem target_commit (b : Builder) (id : UInt32) (d : InstData) (vals : I)
    (room : Room b vals.size) (t : Target b id) :
    Target (commit b d vals).2 id := by
  have h := record b d vals room
  refine ⟨(committed b d vals room t.aligned).2,status_commit b d vals room t.indexed,?_,?_,?_⟩
  · rw [h.blocks]; exact t.inside
  · rw [h.position]; exact t.other
  · let next := ensure (withArgs b vals)
    have old : Available next id := other_status (withArgs b vals) id t.openSlot t.other
    have pos : next.position = b.position := by
      unfold next ensure
      split
      · unfold markAt
        rw [(mark_fields _ _ _ _).2.2.1]
        unfold inserted
        split <;> rfl
      · rfl
    have ne : id ≠ next.position := by rw [pos]; exact t.other
    unfold commit installed
    dsimp only
    split
    · exact different_mark (Transfer.place next (operandRow b d vals)) id next.position filledStatus _ old ne
    · exact old


theorem violation_ready (b : Builder) (id : UInt32) (w : Target b id)
    (ready : Ready b) (count : b.f.insts.size + 2 ≤ invalid.toNat)
    (vals : b.f.vals.size + 1 < invalid.toNat) (args : b.f.args.size + 1 < 2^32)
    (results : b.f.results.size + 1 < 2^32) :
    b.f.blocks.size < 2^64 ∧ ViolationRoom { b with position := id } := by
  have small := Nat.lt_trans w.aligned.fits (Nat.lt_trans invalid.toNat_lt (by decide : 2^32 < 2^64))
  have writable : Writable { b with position := id } :=
    ⟨w.inside.1,open_target _ _ w.openSlot,Nat.lt_of_le_of_lt w.indexed small⟩
  have room : Room { b with position := id } 1 :=
    ⟨ready,writable,w.inside.2,by dsimp only; omega,by dsimp only; omega,args,by dsimp only; omega⟩
  exact ⟨small,room,count,vals,results⟩

theorem target_pipeline (b : Builder) (id x ctx : UInt32) (off : Int32) (code : Int64)
    (ok : Capacity b ctx 2) (t : Target b id) :
    let out := (pipeline b x ctx off code).2
    out.f.blocks.size < 2^64 ∧ ViolationRoom { out with position := id } := by
  obtain ⟨a,m,z⟩ := capacity b x ctx off code ok.space
  let s := stored b x ctx off
  let c := coded s.2 code
  let r := returned c.2 c.1
  have st : Recorded b (storeRow off) #[x,ctx] s := record _ _ _ a
  have lit : Generated s.2 (statusRow code) #[] ty_i64.code c := typed_one _ _ _ _ m
  have ret : Recorded c.2 (row returnCat 0 0) #[c.1] r := record _ _ _ z
  have u : Target s.2 id := target_commit b id (storeRow off) #[x,ctx] a t
  have v : Target c.2 id := target_single _ id (statusRow code) #[] ty_i64.code m u
  have w : Target r.2 id := target_commit _ id (row returnCat 0 0) #[c.1] z v
  have ready : Ready r.2 := (committed _ (row returnCat 0 0) #[c.1] z v.aligned).1
  have count : r.2.f.insts.size + 2 ≤ invalid.toNat := by
    rw [ret.count,lit.count,st.count]
    have i := ok.insts
    unfold exitSlots at i
    omega
  have vals : r.2.f.vals.size + 1 < invalid.toNat := by
    rw [ret.unchanged,lit.values,Array.size_push,st.unchanged]
    have := ok.vals
    omega
  have args : r.2.f.args.size + 1 < 2^32 := by
    rw [ret.args,lit.args,st.args]
    have i := ok.args
    unfold exitSlots at i
    simp
    omega
  have results : r.2.f.results.size + 1 < 2^32 := by
    rw [ret.results,lit.results,Array.size_push,st.results]
    have := ok.results
    omega
  exact violation_ready r.2 id w ready count vals args results

theorem target_convert (seed : ArithmeticSeeds) (b : Builder) (id x ctx op ty : UInt32) (n : Nat)
    (ok : Capacity b ctx (n+1)) (t : Target b id) (input : InRange x b.f.vals.size)
    (opcode : op ≠ 0 ∧ ¬op > lastConvert) :
    let out := convertAnswer b op ty x
    Capacity out.2 ctx n ∧ Target out.2 id ∧ InRange out.1 out.2.f.vals.size := by
  have a := ok.args
  unfold exitSlots at a
  have room : Room b 1 := { ok.space.toRoom with args := by omega }
  obtain ⟨_,h,c⟩ := converted seed b x ctx op ty n ok input opcode
  exact ⟨c,target_single b id (row convertCat op ty) #[x] ty room t,h.valid⟩

theorem target_pack (seed : ArithmeticSeeds) (b : SessionBuilder) (id : UInt32) (ctx : Value)
    (kind : UInt64) (v : Value) (ok : Capacity b.raw ctx.id (2 + conversions kind))
    (t : Target b.raw id) (valid : InRange v.id b.raw.f.vals.size) :
    let word := packedResult b kind v
    Capacity word.2.raw ctx.id 2 ∧ Target word.2.raw id := by
  unfold conversions at ok
  unfold packedResult
  split
  next w =>
    rw [ite_eq_left w] at ok
    obtain ⟨cap,out,_⟩ := target_convert seed b.raw id v.id ctx.id bitcastOp ty_i64.code 2 ok t valid (by decide)
    exact ⟨cap,out⟩
  next w =>
    rw [ite_eq_right w] at ok
    split
    next n =>
      rw [ite_eq_left n] at ok
      obtain ⟨cap,next,good⟩ := target_convert seed b.raw id v.id ctx.id bitcastOp ty_i32.code 3 ok t valid (by decide)
      obtain ⟨room,out,_⟩ := target_convert seed _ id _ ctx.id unsignedOp ty_i64.code 2 cap next good (by decide)
      exact ⟨room,out⟩
    next n =>
      rw [ite_eq_right n] at ok
      exact ⟨ok,t⟩


theorem reduce_capacity {b : Builder} {ctx : UInt32} {n m : Nat}
    (ok : Capacity b ctx n) (le : m ≤ n) : Capacity b ctx m := by
  obtain ⟨r,w,p,c,i,a,l,s⟩ := ok
  exact ⟨r,w,p,c,by omega,by omega,by omega,by omega⟩

theorem aggregate_ready (b : Builder) (ctx id : UInt32) (ok : Capacity b ctx 3) (t : Target b id) :
    Capacity (coded b 0).2 ctx 2 ∧ Target (coded b 0).2 id := by
  have room : Room b 0 := { ok.space.toRoom with args := by have := ok.args; omega }
  have h := typed_one b (statusRow 0) ty_i64.code #[] room
  unfold coded
  refine ⟨⟨h.preserves.ready,h.preserves.writable,?_,?_,?_,?_,?_,?_⟩,
    target_single b id (statusRow 0) #[] ty_i64.code room t⟩
  · rw [h.preserves.position,h.preserves.blocks]; exact ok.inside
  · rw [h.values,Array.size_push]; exact ⟨ok.context.1,Nat.lt_succ_of_lt ok.context.2⟩
  · rw [h.count]; have := ok.insts; omega
  · rw [h.args,Array.append_empty]; have := ok.args; omega
  · rw [h.values,Array.size_push]; have := ok.vals; omega
  · rw [h.results,Array.size_push]; have := ok.results; omega

-- The scalar case needs its conversions and a live operand. Aggregate
-- data have already been copied, so the tail creates its own zero.
def EntryRoom (b : SessionBuilder) (ctx : Value) (scalar : Bool) (kind : UInt64) (v : Value) :=
  if scalar then Capacity b.raw ctx.id (2 + conversions kind) ∧ InRange v.id b.raw.f.vals.size
  else Capacity b.raw ctx.id 3

theorem entry_input (b : SessionBuilder) (ctx : Value) (scalar : Bool) (kind : UInt64)
    (v : Value) (id : UInt32) (ok : EntryRoom b ctx scalar kind v) (t : Target b.raw id) :
    let word := selected b scalar v
    Inputs b ctx scalar kind v ∧ Capacity word.2.raw ctx.id (2 + conversions (selectedKind scalar kind)) ∧
      Target word.2.raw id := by
  cases scalar
  · have cap : Capacity b.raw ctx.id 3 := ok
    obtain ⟨room,out⟩ := aggregate_ready b.raw ctx.id id cap t
    exact ⟨reduce_capacity cap (by decide : 2 ≤ 3),room,out⟩
  · have pair : Capacity b.raw ctx.id (2 + conversions kind) ∧ InRange v.id b.raw.f.vals.size := ok
    exact ⟨⟨reduce_capacity pair.1 (Nat.le_add_left _ _),pair.2⟩,pair.1,t⟩

def ExitSpace (b : Builder) (id : UInt32) :=
  b.f.blocks.size < 2^64 ∧ ViolationRoom { b with position := id }

theorem entry_data (b : SessionBuilder) (ctx : Value) (scalar : Bool) (kind : UInt64) (v : Value) :
    let word := selected b scalar v
    let result := packedResult word.2 (selectedKind scalar kind) word.1
    (completeExit b ctx scalar kind v).2.raw =
      (pipeline result.2.raw result.1.id ctx.id failureOffset completedStatus).2 := by
  simp only [completeExit,completion,Bool.false_eq_true,ite_false,finishedBody]

theorem packed_space (seed : ArithmeticSeeds) (b : SessionBuilder) (id : UInt32) (ctx : Value)
    (kind : UInt64) (v : Value) (ok : Capacity b.raw ctx.id (2 + conversions kind))
    (t : Target b.raw id) (valid : InRange v.id b.raw.f.vals.size) (out : Builder)
    (eq : out = (pipeline (packedResult b kind v).2.raw (packedResult b kind v).1.id ctx.id
      failureOffset completedStatus).2) : ExitSpace out id := by
  subst out
  have h := target_pack seed b id ctx kind v ok t valid
  exact target_pipeline _ id _ ctx.id failureOffset completedStatus h.1 h.2

theorem entry_target (seed : ArithmeticSeeds) (b : SessionBuilder) (ctx : Value) (scalar : Bool)
    (kind : UInt64) (v : Value) (id : UInt32) (ok : EntryRoom b ctx scalar kind v) (t : Target b.raw id) :
    ExitSpace (completeExit b ctx scalar kind v).2.raw id := by
  obtain ⟨inputs,cap,target⟩ := entry_input b ctx scalar kind v id ok t
  let word := selected b scalar v
  have valid := (completed_input b ctx scalar kind v inputs).2
  exact packed_space seed word.2 id ctx (selectedKind scalar kind) word.1 cap target valid _
    (entry_data b ctx scalar kind v)

theorem entry_exact (seed : ArithmeticSeeds) (base : Declare) (b : SessionBuilder)
    (ctx : Value) (scalar : Bool) (kind : UInt64) (v : Value) (id : UInt32)
    (ok : EntryRoom b ctx scalar kind v) (t : Target b.raw id) :
    Stable (fun k => runComplete seed base k b ctx scalar kind v ⟨id⟩)
      (fun k => «session_complete$fuel» (k+7) b ctx scalar kind v ⟨id⟩)
      (violationBody (completeExit b ctx scalar kind v).2 id violationStatus) := by
  obtain ⟨small,room⟩ := entry_target seed b ctx scalar kind v id ok t
  exact complete_exact seed base b ctx scalar kind v id (entry_input b ctx scalar kind v id ok t).1 small room

end Resumption.Vesper.Session
