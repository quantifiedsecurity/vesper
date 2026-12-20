namespace Resumption.Vesper.Session
open Transfer ResumeEquations

abbrev ReadCall := SessionBuilder → Ty → UInt32 → Value → Int32 → Binding
abbrev AddCall := SessionBuilder → Value → Int64 → Binding
abbrev Preparation := SessionParkPrep × SessionBuilder

-- Layout of the native context, evidence vector and handler slots.
abbrev evidenceOffset : Int32 := 48
abbrev slotsOffset : Int32 := 8
abbrev slotBytes : UInt64 := 32
abbrev identityOffset : Int32 := 0
abbrev handlerOffset : Int32 := 16
abbrev stateOffset : Int32 := 24
abbrev dataOffset : Int32 := 56

def displacement (depth : UInt64) := Int64.ofInt (Int.ofNat (depth * slotBytes).toNat)

def address (get : ReadCall) (plus : AddCall) (b : SessionBuilder) (ptr : Ty) (ctx : Value)
    (off : Int64) : Binding :=
  let base := get b ptr mem_trusted ctx dataOffset
  plus base.2 base.1 off

def prepare (get : ReadCall) (plus : AddCall) (b : SessionBuilder) (ptr : Ty) (ctx : Value)
    (depth : UInt64) (buffer : Bool) (off : Int64) : Preparation :=
  let vector := get b ptr mem_trusted ctx evidenceOffset
  let slots := get vector.2 ptr mem_trusted vector.1 slotsOffset
  let slot := plus slots.2 slots.1 (displacement depth)
  let tag := get slot.2 ty_i64 mem_trusted slot.1 identityOffset
  let handler := get tag.2 ptr mem_trusted slot.1 handlerOffset
  let state := get handler.2 ptr mem_trusted slot.1 stateOffset
  if buffer then
    let staged := address get plus state.2 ptr ctx off
    (⟨tag.1,true,staged.1⟩,staged.2)
  else (⟨tag.1,false,value_of_word 0⟩,state.2)

def readFields (get : ReadCall) : ReadCall :=
  fun b t flags ptr off => rawResult b (get b t flags ptr off)

def addFields (plus : AddCall) : AddCall :=
  fun b x off => rawResult b (plus b x off)

theorem address_calls (get : ReadCall) (plus : AddCall) (b : SessionBuilder) (ptr : Ty)
    (ctx : Value) (off : Int64) :
    openDataV (openData get plus) b ptr ctx off = address (readFields get) (addFields plus) b ptr ctx off := by
  rfl

theorem preparation_calls (get : ReadCall) (plus : AddCall) (b : SessionBuilder) (ptr : Ty)
    (ctx : Value) (depth : UInt64) (buffer : Bool) (off : Int64) :
    openPrepV (openPrep get plus) b ptr ctx depth buffer off =
      prepare (readFields get) (addFields plus) b ptr ctx depth buffer off := by
  cases buffer <;> rfl

private theorem load_frame {k : Nat} {b : SessionBuilder} {ptr : Ty}
    {flags : UInt32} {x : Value} {off : Int32} {out : Binding}
    (run : «ins_load$fuel» k b ptr flags x off = some out) :
    { b with raw := out.2.raw } = out.2 := by
  cases k <;> simp only [«ins_load$fuel», Option.bind_eq_bind, Option.bind_eq_some_iff,
    Option.pure_def, Option.some.injEq] at run
  · cases run
  obtain ⟨_, _, rfl⟩ := run
  rfl

private theorem plus_frame {k : Nat} {b : SessionBuilder} {x : Value} {off : Int64} {out : Binding}
    (run : «ins_iadd_imm$fuel» k b x off = some out) :
    { b with raw := out.2.raw } = out.2 := by
  cases k <;> simp only [«ins_iadd_imm$fuel», Option.bind_eq_bind, Option.bind_eq_some_iff,
    Option.pure_def, Option.some.injEq] at run
  · cases run
  obtain ⟨_, _, rfl⟩ := run
  rfl

theorem address_path (k : Nat) (b : SessionBuilder) (ptr : Ty) (ctx : Value)
    (off : Int64) (base out : Binding)
    (get : «ins_load$fuel» k b ptr mem_trusted ctx dataOffset = some base)
    (plus : «ins_iadd_imm$fuel» k base.2 base.1 off = some out) :
    «session_data_addr_v2$fuel» (k+3) b ptr ctx off = some out := by
  have baseFrame := load_frame get
  have outFrame := raw_chain baseFrame (plus_frame plus)
  unfold dataOffset at get
  simp only [«session_data_addr_v2$fuel»,«$block_session_data_addr_v2_0$fuel»,
    «emit_session_data_offset$fuel»,get,baseFrame,plus,outFrame,Option.bind_eq_bind,Option.bind_some,Option.pure_def]

theorem preparation_path (k : Nat) (b : SessionBuilder) (ptr : Ty) (ctx : Value)
    (depth : UInt64) (buffer : Bool) (off : Int64) (vector slots slot tag handler state : Binding)
    (ev : «ins_load$fuel» k b ptr mem_trusted ctx evidenceOffset = some vector)
    (table : «ins_load$fuel» k vector.2 ptr mem_trusted vector.1 slotsOffset = some slots)
    (loc : «ins_iadd_imm$fuel» k slots.2 slots.1 (displacement depth) = some slot)
    (key : «ins_load$fuel» k slot.2 ty_i64 mem_trusted slot.1 identityOffset = some tag)
    (fn : «ins_load$fuel» k tag.2 ptr mem_trusted slot.1 handlerOffset = some handler)
    (env : «ins_load$fuel» k handler.2 ptr mem_trusted slot.1 stateOffset = some state)
    (out : Preparation)
    (finish : if buffer then ∃ base staged : Binding,
        «ins_load$fuel» k state.2 ptr mem_trusted ctx dataOffset = some base ∧
        «ins_iadd_imm$fuel» k base.2 base.1 off = some staged ∧
        out = (⟨tag.1,true,staged.1⟩,staged.2)
      else out = (⟨tag.1,false,value_of_word 0⟩,state.2)) :
    «session_park_prep_v2$fuel» (k+3) b ptr ctx depth buffer off = some out := by
  have fv := load_frame ev
  have ft := raw_chain fv (load_frame table)
  have fl := raw_chain ft (plus_frame loc)
  have fk := raw_chain fl (load_frame key)
  have ff := raw_chain fk (load_frame fn)
  have fe := raw_chain ff (load_frame env)
  unfold evidenceOffset at ev
  unfold slotsOffset at table
  unfold displacement slotBytes at loc
  unfold identityOffset at key
  unfold handlerOffset at fn
  unfold stateOffset at env
  cases buffer
  · simp only [Bool.false_eq_true,ite_false] at finish
    simp only [«session_park_prep_v2$fuel»,«$block_session_park_prep_v2_0$fuel»,
      «emit_session_park_prep$fuel»,ev,fv,table,ft,loc,fl,key,fk,fn,ff,env,fe,Option.bind_eq_bind,Option.bind_some,
      Option.pure_def,Bool.false_eq_true,ite_false,finish]
  · simp only [ite_true] at finish
    obtain ⟨base,staged,get,plus,rfl⟩ := finish
    have fb := raw_chain fe (load_frame get)
    have fs := raw_chain fb (plus_frame plus)
    unfold dataOffset at get
    simp only [«session_park_prep_v2$fuel»,«$block_session_park_prep_v2_0$fuel»,
      «emit_session_park_prep$fuel»,ev,fv,table,ft,loc,fl,key,fk,fn,ff,env,fe,Option.bind_eq_bind,Option.bind_some,
      Option.pure_def,ite_true,get,fb,plus,fs]


abbrev loadCat : UInt32 := 13
abbrev regularLoad : UInt32 := 1
abbrev immediateCat : UInt32 := 5
abbrev addOpcode : UInt32 := 1

def loadRow (ty : Ty) (flags : UInt32) (off : Int32) :=
  { row loadCat regularLoad ty.code with flags, offset := UInt64.ofInt (Int64.ofInt off.toInt).toInt }

def plusRow (b : Builder) (x : UInt32) (off : Int64) :=
  { row immediateCat addOpcode («Builder::ty_of» b x) with imm := UInt64.ofInt off.toInt }

def readAt (s : ArithmeticSeeds) (k : Nat) := openInsLoad (openLoad (oneAt s k))

def plusAt (s : ArithmeticSeeds) (k : Nat) :=
  openPlus (openInsBinaryImm (openRawBinaryImm (oneAt s k)))

private theorem read_fields (s : ArithmeticSeeds) (k : Nat) :
    readFields (readAt s k) = readAt s k := rfl

private theorem add_fields (s : ArithmeticSeeds) (k : Nat) :
    addFields (plusAt s k) = plusAt s k := rfl

def unaryResult (b : SessionBuilder) (x : Value) (d : InstData) (ty : UInt32) :=
  bindValue b (oneAnswer (builtArgs b.raw d #[x.id] ty))

def loaded (b : SessionBuilder) (ty : Ty) (flags : UInt32) (x : Value) (off : Int32) :=
  unaryResult b x (loadRow ty flags off) ty.code

def added (b : SessionBuilder) (x : Value) (off : Int64) :=
  unaryResult b x (plusRow b.raw x.id off) («Builder::ty_of» b.raw x.id)

theorem read_calls (one : One) (b : SessionBuilder) (ty : Ty) (flags : UInt32) (x : Value) (off : Int32) :
    openInsLoad (openLoad one) b ty flags x off =
    bindValue b (one b.raw (loadRow ty flags off) #[x.id] ty.code) := by
  rfl

theorem read_path (k : Nat) (b : SessionBuilder) (ty : Ty) (flags : UInt32) (x : Value) (off : Int32)
    (out : UInt32 × Builder)
    (done : «Builder::one$fuel» k b.raw (loadRow ty flags off) #[x.id] ty.code = some out) :
    «ins_load$fuel» (k+11) b ty flags x off = some (bindValue b out) := by
  simp only [«ins_load$fuel»,«Builder::load$fuel»,
    «$block_Builder::load_0$fuel»,
    «$block_Builder::load_2$fuel»,
    «$block_Builder::load_3$fuel»,
    «$block_Builder::load_5$fuel»,
    «$block_Builder::load_6$fuel»,
    «$block_Builder::load_9$fuel»,
    «$block_Builder::load_10$fuel»,
    «$block_Builder::load_12$fuel»,
    «$block_Builder::load_13$fuel»]
  unfold loadRow loadCat regularLoad at done
  have arg : single x.id = #[x.id] := rfl
  simp only [arg,done,Option.bind_eq_bind,Option.bind_some]
  rfl

theorem plus_calls (one : One) (b : SessionBuilder) (x : Value) (off : Int64)
    (ready : Ready b.raw) (valid : «Builder::valid» b.raw x.id = (true,b.raw)) :
    openPlus (openInsBinaryImm (openRawBinaryImm one)) b x off =
      bindValue b (one b.raw (plusRow b.raw x.id off) #[x.id] («Builder::ty_of» b.raw x.id)) := by
  simp only [openPlus,openInsBinaryImm,openRawBinaryImm,no_error _ ready,valid,
    Bool.not_true,Bool.false_eq_true,ite_false]
  rfl

theorem plus_path (k : Nat) (b : SessionBuilder) (x : Value) (off : Int64)
    (ready : Ready b.raw) (valid : «Builder::valid» b.raw x.id = (true,b.raw))
    (out : UInt32 × Builder)
    (done : «Builder::one$fuel» k b.raw (plusRow b.raw x.id off) #[x.id]
      («Builder::ty_of» b.raw x.id) = some out) :
    «ins_iadd_imm$fuel» (k+20) b x off = some (bindValue b out) := by
  simp only [«ins_iadd_imm$fuel»,«ins_binary_imm$fuel»,«Builder::binary_imm$fuel»,
    «$block_Builder::binary_imm_0$fuel»,
    «$block_Builder::binary_imm_1$fuel»,
    «$block_Builder::binary_imm_3$fuel»,
    «$block_Builder::binary_imm_4$fuel»,
    «$block_Builder::binary_imm_6$fuel»,
    «$block_Builder::binary_imm_10$fuel»,
    «$block_Builder::binary_imm_12$fuel»,
    «$block_Builder::binary_imm_17$fuel»,
    «$block_Builder::binary_imm_18$fuel»,
    «$block_Builder::binary_imm_21$fuel»,
    «$block_Builder::binary_imm_22$fuel»,
    «$block_Builder::binary_imm_24$fuel»,
    «$block_Builder::binary_imm_25$fuel»,
    «$block_Builder::binary_imm_28$fuel»,
    «$block_Builder::binary_imm_29$fuel»,
    «$block_Builder::binary_imm_31$fuel»,
    «$block_Builder::binary_imm_32$fuel»,
    no_error _ ready,valid,Bool.not_true,Bool.false_eq_true,ite_false,ite_true]
  unfold plusRow immediateCat addOpcode at done
  have arg : single x.id = #[x.id] := rfl
  simp only [arg,done,Option.bind_eq_bind,Option.bind_some]
  rfl


structure Produced (b : SessionBuilder) (ctx : Value) (n : Nat) (x : Value)
    (d : InstData) (ty : UInt32) (out : Binding) : Prop where
  emitted : Generated b.raw d #[x.id] ty (out.1.id,out.2.raw)
  capacity : Capacity out.2.raw ctx.id n

theorem Produced.retain {b : SessionBuilder} {ctx : Value} {n : Nat} {x : Value}
    {d : InstData} {ty : UInt32} {out : Binding}
    (p : Produced b ctx n x d ty out) {v : UInt32} (h : InRange v b.raw.f.vals.size) :
    InRange v out.2.raw.f.vals.size := by
  have eq : out.2.raw.f.vals = _ := p.emitted.values
  rw [eq,Array.size_push]
  exact ⟨h.1,Nat.lt_succ_of_lt h.2⟩

theorem unary_exact (s : ArithmeticSeeds) (b : SessionBuilder) (ctx : Value) (n : Nat)
    (x : Value) (d : InstData) (ty : UInt32) (straight : Straight d)
    (ok : Capacity b.raw ctx.id (n+1)) (valid : InRange x.id b.raw.f.vals.size) :
    Stable (fun k => oneAt s k b.raw d #[x.id] ty)
      (fun k => «Builder::one$fuel» k b.raw d #[x.id] ty)
      (oneAnswer (builtArgs b.raw d #[x.id] ty)) ∧
    Produced b ctx n x d ty (unaryResult b x d ty) := by
  have a := ok.args
  unfold exitSlots at a
  have room : Room b.raw 1 := { ok.space.toRoom with args := by omega }
  have small : b.raw.f.vals.size < 2^64 := by have := room.vals; have := invalid.toNat_lt; omega
  have h := typed_one b.raw d ty #[x.id] room
  refine ⟨single_exact b.raw ok.writable ok.ready small d straight ty #[x.id]
    (by change 1 < 2^64; decide) (by simp [valid]) s,h,h.preserves.ready,h.preserves.writable,?_,?_,?_,?_,?_,?_⟩
  all_goals simp only [unaryResult,bindValue]
  · rw [h.preserves.position,h.preserves.blocks]; exact ok.inside
  · rw [h.values,Array.size_push]
    exact ⟨ok.context.1,Nat.lt_succ_of_lt ok.context.2⟩
  · rw [h.count]; have := ok.insts; omega
  · rw [h.args,Array.size_append]; have := ok.args
    change b.raw.f.args.size + 1 + n + exitSlots < _
    omega
  · rw [h.values,Array.size_push]; have := ok.vals; omega
  · rw [h.results,Array.size_push]; have := ok.results; omega

theorem load_exact (s : ArithmeticSeeds) (b : SessionBuilder) (ctx : Value) (n : Nat)
    (ty : Ty) (flags : UInt32) (x : Value) (off : Int32)
    (ok : Capacity b.raw ctx.id (n+1)) (valid : InRange x.id b.raw.f.vals.size) :
    Stable (fun k => readAt s k b ty flags x off)
      (fun k => «ins_load$fuel» k b ty flags x off) (loaded b ty flags x off) ∧
    Produced b ctx n x (loadRow ty flags off) ty.code (loaded b ty flags x off) := by
  have cat : (loadRow ty flags off).cat = loadCat := rfl
  have straight : Straight (loadRow ty flags off) := by constructor <;> rw [cat] <;> decide
  obtain ⟨⟨q,run⟩,h⟩ := unary_exact s b ctx n x _ ty.code straight ok valid
  refine ⟨⟨q+11,?_⟩,h⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+11 := ⟨k-11,by omega⟩
  refine ⟨?_,read_path m b ty flags x off _ (run m (by omega)).2⟩
  simp only [readAt,read_calls,(run (m+11) (by omega)).1]
  rfl

theorem add_exact (s : ArithmeticSeeds) (b : SessionBuilder) (ctx : Value) (n : Nat)
    (x : Value) (off : Int64)
    (ok : Capacity b.raw ctx.id (n+1)) (valid : InRange x.id b.raw.f.vals.size) :
    Stable (fun k => plusAt s k b x off)
      (fun k => «ins_iadd_imm$fuel» k b x off) (added b x off) ∧
    Produced b ctx n x (plusRow b.raw x.id off) («Builder::ty_of» b.raw x.id) (added b x off) := by
  have cat : (plusRow b.raw x.id off).cat = immediateCat := rfl
  have straight : Straight (plusRow b.raw x.id off) := by constructor <;> rw [cat] <;> decide
  obtain ⟨⟨q,run⟩,h⟩ := unary_exact s b ctx n x _ («Builder::ty_of» b.raw x.id) straight ok valid
  have small : b.raw.f.vals.size < 2^64 := by have := ok.vals; have := invalid.toNat_lt; omega
  have test := accepted_value _ _ small valid
  refine ⟨⟨q+20,?_⟩,h⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+20 := ⟨k-20,by omega⟩
  refine ⟨?_,plus_path m b x off ok.ready test _ (run m (by omega)).2⟩
  simp only [plusAt,plus_calls _ b x off ok.ready test,(run (m+20) (by omega)).1]
  rfl


-- Retain each intermediate state explicitly. In particular the handler and
-- state loads advance the builder even though neither value is returned.
def ReadStep (s : ArithmeticSeeds) (b : SessionBuilder) (ty : Ty) (x : Value) (off : Int32)
    (out : Binding) (k : Nat) :=
  readAt s k b ty mem_trusted x off = out ∧
  «ins_load$fuel» k b ty mem_trusted x off = some out

def PlusStep (s : ArithmeticSeeds) (b : SessionBuilder) (x : Value) (off : Int64)
    (out : Binding) (k : Nat) :=
  plusAt s k b x off = out ∧ «ins_iadd_imm$fuel» k b x off = some out

theorem read_step (s : ArithmeticSeeds) (b : SessionBuilder) (ctx : Value) (n : Nat)
    (ty : Ty) (x : Value) (off : Int32)
    (ok : Capacity b.raw ctx.id (n+1)) (valid : InRange x.id b.raw.f.vals.size) :
    ∃ (out : Binding) (q : Nat), loaded b ty mem_trusted x off = out ∧
      Produced b ctx n x (loadRow ty mem_trusted off) ty.code out ∧
      ∀ k ≥ q, ReadStep s b ty x off out k := by
  obtain ⟨⟨q,run⟩,h⟩ := load_exact s b ctx n ty mem_trusted x off ok valid
  exact ⟨_,q,rfl,h,run⟩

theorem add_step (s : ArithmeticSeeds) (b : SessionBuilder) (ctx : Value) (n : Nat)
    (x : Value) (off : Int64)
    (ok : Capacity b.raw ctx.id (n+1)) (valid : InRange x.id b.raw.f.vals.size) :
    ∃ (out : Binding) (q : Nat), added b x off = out ∧
      Produced b ctx n x (plusRow b.raw x.id off) («Builder::ty_of» b.raw x.id) out ∧
      ∀ k ≥ q, PlusStep s b x off out k := by
  obtain ⟨⟨q,run⟩,h⟩ := add_exact s b ctx n x off ok valid
  exact ⟨_,q,rfl,h,run⟩

def dataAt (s : ArithmeticSeeds) (k : Nat) := openDataV (openData (readAt s k) (plusAt s k))
def parkAt (s : ArithmeticSeeds) (k : Nat) := openPrepV (openPrep (readAt s k) (plusAt s k))

theorem address_exact (s : ArithmeticSeeds) (b : SessionBuilder) (ctx : Value) (ptr : Ty)
    (off : Int64) (n : Nat) (ok : Capacity b.raw ctx.id (n+2)) :
    let out := address loaded added b ptr ctx off
    Stable (fun k => dataAt s k b ptr ctx off)
      (fun k => «session_data_addr_v2$fuel» k b ptr ctx off) out ∧
    Capacity out.2.raw ctx.id n ∧ InRange out.1.id out.2.raw.f.vals.size := by
  obtain ⟨base,p,get,h,r⟩ := read_step s b ctx (n+1) ptr ctx dataOffset ok ok.context
  obtain ⟨dest,q,add,t,a⟩ := add_step s base.2 ctx n base.1 off h.capacity h.emitted.valid
  simp only [address,get,add]
  refine ⟨⟨p+q+3,?_⟩,t.capacity,t.emitted.valid⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+3 := ⟨k-3,by omega⟩
  refine ⟨?_,address_path m b ptr ctx off base dest (r m (by omega)).2 (a m (by omega)).2⟩
  simp only [dataAt,address_calls,read_fields,add_fields,address,(r (m+3) (by omega)).1,(a (m+3) (by omega)).1]

def stageCount (buffer : Bool) : Nat := if buffer then 2 else 0

def Parked (ctx : Value) (buffer : Bool) (n : Nat) (out : Preparation) :=
  Capacity out.2.raw ctx.id n ∧ InRange out.1.identity.id out.2.raw.f.vals.size ∧
  out.1.has_staged = buffer ∧
  (if buffer then InRange out.1.staged.id out.2.raw.f.vals.size else out.1.staged.id = 0)

theorem park_exact (s : ArithmeticSeeds) (b : SessionBuilder) (ctx : Value) (ptr : Ty)
    (depth : UInt64) (buffer : Bool) (off : Int64) (n : Nat)
    (ok : Capacity b.raw ctx.id (n + stageCount buffer + 6)) :
    let out := prepare loaded added b ptr ctx depth buffer off
    Stable (fun k => parkAt s k b ptr ctx depth buffer off)
      (fun k => «session_park_prep_v2$fuel» k b ptr ctx depth buffer off) out ∧
    Parked ctx buffer n out := by
  let m := n + stageCount buffer
  obtain ⟨vec,p,ev,h,r⟩ := read_step s b ctx (m+5) ptr ctx evidenceOffset ok ok.context
  obtain ⟨tab,q,tbl,j,t⟩ := read_step s vec.2 ctx (m+4) ptr vec.1 slotsOffset h.capacity h.emitted.valid
  obtain ⟨slot,u,loc,l,a⟩ := add_step s tab.2 ctx (m+3) tab.1 (displacement depth) j.capacity j.emitted.valid
  obtain ⟨tag,v,key,y,d⟩ := read_step s slot.2 ctx (m+2) ty_i64 slot.1 identityOffset l.capacity l.emitted.valid
  obtain ⟨fn,w,handler,z,e⟩ := read_step s tag.2 ctx (m+1) ptr slot.1 handlerOffset y.capacity
    (y.retain l.emitted.valid)
  obtain ⟨env,f,state,g,i⟩ := read_step s fn.2 ctx m ptr slot.1 stateOffset z.capacity
    (z.retain (y.retain l.emitted.valid))
  have live := g.retain (z.retain y.emitted.valid)
  simp only [prepare,ev,tbl,loc,key,handler,state]
  cases buffer
  · simp only [Bool.false_eq_true,ite_false]
    refine ⟨⟨p+q+u+v+w+f+3,?_⟩,g.capacity,live,rfl,rfl⟩
    intro k hk
    obtain ⟨o,rfl⟩ : ∃ o, k = o+3 := ⟨k-3,by omega⟩
    refine ⟨?_,preparation_path o b ptr ctx depth false off vec tab slot tag fn env
      (r o (by omega)).2 (t o (by omega)).2 (a o (by omega)).2 (d o (by omega)).2
      (e o (by omega)).2 (i o (by omega)).2 _ (by simp only [Bool.false_eq_true,ite_false])⟩
    simp only [parkAt,preparation_calls,read_fields,add_fields,prepare,(r (o+3) (by omega)).1,(t (o+3) (by omega)).1,
      (a (o+3) (by omega)).1,(d (o+3) (by omega)).1,(e (o+3) (by omega)).1,(i (o+3) (by omega)).1,
      Bool.false_eq_true,ite_false]
  · obtain ⟨base,jb,db,br,rb⟩ := read_step s env.2 ctx (n+1) ptr ctx dataOffset g.capacity g.capacity.context
    obtain ⟨dest,jd,st,dr,rd⟩ := add_step s base.2 ctx n base.1 off br.capacity br.emitted.valid
    simp only [ite_true,address,db,st]
    refine ⟨⟨p+q+u+v+w+f+jb+jd+3,?_⟩,dr.capacity,dr.retain (br.retain live),rfl,dr.emitted.valid⟩
    intro k hk
    obtain ⟨o,rfl⟩ : ∃ o, k = o+3 := ⟨k-3,by omega⟩
    refine ⟨?_,preparation_path o b ptr ctx depth true off vec tab slot tag fn env
      (r o (by omega)).2 (t o (by omega)).2 (a o (by omega)).2 (d o (by omega)).2
      (e o (by omega)).2 (i o (by omega)).2 _ ?_⟩
    · simp only [parkAt,preparation_calls,read_fields,add_fields,prepare,(r (o+3) (by omega)).1,(t (o+3) (by omega)).1,
        (a (o+3) (by omega)).1,(d (o+3) (by omega)).1,(e (o+3) (by omega)).1,(i (o+3) (by omega)).1,
        ite_true,address,(rb (o+3) (by omega)).1,(rd (o+3) (by omega)).1]
    · simp only [ite_true]
      exact ⟨base,dest,(rb o (by omega)).2,(rd o (by omega)).2,rfl⟩

end Resumption.Vesper.Session
