namespace Resumption.Vesper.Scalar
open ResumeEquations Transfer Temporaries

abbrev noReadMask : UInt64 := 2199023255552
abbrev abortMask : UInt64 := 35184372088832

theorem load_row (i : Index) (p : Place) (a : Request) (key : UInt32)
    (x y : UInt64) (ok : RowInputs i p a key x y) :
    «Program::inst» i.program (targetInst i p) = a.inst := by
  simp only [«Program::inst»,«$block_Program::inst_0»,ok.row]
  rfl

def resolving (s : Transport) (n : Nat) :=
  openResolveOps (refreshAt s.refresh n) (openRecv (recvSteps s.receiver n))

def relay (ops : U) (state : ReadResult) : ReadResult :=
  ((),receivers ops ops.size 0 state.2.1,state.2.2)

theorem resolve_read (s : Transport) (body : Body) (b : SessionBuilder) (kind : UInt64)
    (ops : U) (state : ReadResult) (same : state.2.2.helpers = b.helpers) (enabled : kind &&& noReadMask = 0)
    (fits : ops.size < 2^64)
    (used : Stable (fun n => refreshAt s.refresh n body b ops)
      (fun n => «Body::read_operands$fuel» n body b ops) state) :
    Stable (fun n => resolving s n body b kind ops)
      (fun n => «Body::resolve_operands$fuel» n body b kind ops) (relay ops state) := by
  obtain ⟨q,read⟩ := used
  obtain ⟨p,recv⟩ := receiver_exact s.receiver state.2.1 ops fits
  refine ⟨max p q+4,?_⟩
  intro k hk
  obtain ⟨f,h⟩ := Nat.exists_eq_add_of_le (show 4 ≤ k by omega)
  rw [Nat.add_comm] at h
  subst k
  have ra := (read (f+4) (by omega)).1
  have rb := (read (f+1) (by omega)).2
  have sa := (recv (f+4) (by omega)).1
  have sb := (recv f (by omega)).2
  unfold noReadMask at enabled
  simp only [resolving,openResolveOps,«Body::resolve_operands$fuel»,
    «$block_Body::resolve_operands_0$fuel»,«$block_Body::resolve_operands_1$fuel»,
    «$block_Body::resolve_operands_3$fuel»,enabled,beq_self_eq_true,ite_true,ra,rb,commit_helpers b state.2.2 same,
    Option.bind_eq_bind,Option.bind_some,sa,sb]
  exact ⟨rfl,rfl⟩

-- NO_READ deliberately bypasses register access, even in refresh-all
-- mode. It still applies the entry receiver for each listed operand.
theorem resolve_skipped (s : Transport) (body : Body) (b : SessionBuilder) (kind : UInt64)
    (ops : U) (disabled : kind &&& noReadMask ≠ 0) (fits : ops.size < 2^64) :
    Stable (fun n => resolving s n body b kind ops)
      (fun n => «Body::resolve_operands$fuel» n body b kind ops) (relay ops ((),body,b)) := by
  obtain ⟨p,recv⟩ := receiver_exact s.receiver body ops fits
  refine ⟨p+4,?_⟩
  intro k hk
  obtain ⟨f,h⟩ := Nat.exists_eq_add_of_le (show 4 ≤ k by omega)
  rw [Nat.add_comm] at h
  subst k
  have sa := (recv (f+4) (by omega)).1
  have sb := (recv f (by omega)).2
  unfold noReadMask at disabled
  simp only [resolving,openResolveOps,«Body::resolve_operands$fuel»,
    «$block_Body::resolve_operands_0$fuel»,«$block_Body::resolve_operands_2$fuel»,
    «$block_Body::resolve_operands_3$fuel»,beq_eq_false_iff_ne.mpr disabled,
    Bool.false_eq_true,ite_false,sa,sb,Option.bind_eq_bind,Option.bind_some]
  exact ⟨rfl,rfl⟩

def relayed (a : Request) (kind x y : UInt64) (val : UInt64 → Value) :=
  relay #[x,y] (if kind &&& noReadMask = 0 then refreshed a.body a.builder #[x,y] val
                else ((),a.body,a.builder))

def Current (a : Request) (kind x y : UInt64) (val : UInt64 → Value) : Prop :=
  if kind &&& noReadMask = 0 then LiveInputs a val x y
  else ∀ j, j = x ∨ j = y → a.body.values[j.toNat]? = some (val j).id

theorem projected_pair (x y : UInt64) (r : ReadResult) :
    (relay #[x,y] r).2.1 = receivers #[x,y] 2 0 r.2.1 := rfl

theorem resolve_values (s : Transport) (a : Request) (kind x y : UInt64) (val : UInt64 → Value)
    (current : Current a kind x y val) :
    let out := relayed a kind x y val
    Stable (fun n => resolving s n a.body a.builder kind #[x,y])
      (fun n => «Body::resolve_operands$fuel» n a.body a.builder kind #[x,y]) out ∧
    ∀ j, j = x ∨ j = y → «Body::value» out.2.1 j = actualValue a val j := by
  intro out
  have fits : (#[x,y] : U).size < 2^64 := by change 2 < 2^64; decide
  by_cases enabled : kind &&& noReadMask = 0 <;>
    simp only [Current,out,relayed,enabled,ite_true,ite_false] at current ⊢
  · refine ⟨resolve_read s _ _ _ _ _ (walk_helpers _ _ _ _ _ _) enabled fits
      (refresh_exact s.refresh _ _ _ _ current.paired current.capacity current.live),?_⟩
    intro j member
    obtain ⟨valid,registered⟩ := current.covered j member
    rw [projected_pair]
    exact refreshed_operand a.body a.builder x y val j member valid registered current.declared
  · refine ⟨resolve_skipped s _ _ _ _ enabled fits,?_⟩
    intro j member
    have valid : j.toNat < a.body.values.size := by
      apply Nat.lt_of_not_ge
      intro outside
      have h := current j member
      rw [Array.getElem?_eq_none (by omega : a.body.values.size ≤ j.toNat)] at h
      contradiction
    rw [projected_pair]
    exact override_pair a.body x y (val j) j member valid (current j member)

def dataArgs (body : Body) (n : UInt64) (ops : U) : Value × Value × Value :=
  let none := Value.mk invalid
  (if n ≥ 1 then «Body::value» body (at64 ops 0) else none,
   if n ≥ 2 then «Body::value» body (at64 ops 1) else none,
   if n ≥ 3 then «Body::value» body (at64 ops 2) else none)

theorem data_arguments (body : Body) (b : SessionBuilder) (n : UInt64) (ops : U) :
    «$block_Body::operand_values_12» ⟨invalid⟩ b n ops body = (dataArgs body n ops,body,b) := by
  by_cases one : n ≥ 1 <;> by_cases two : n ≥ 2 <;> by_cases three : n ≥ 3 <;>
    simp only [«$block_Body::operand_values_12»,«$block_Body::operand_values_13»,
      «$block_Body::operand_values_14»,«$block_Body::operand_values_15»,
      «$block_Body::operand_values_16»,«$block_Body::operand_values_17»,
      «$block_Body::operand_values_18»,«$block_Body::operand_values_19»,
      «$block_Body::operand_values_20»,one,two,three,decide_true,decide_false,
      Bool.false_eq_true,ite_true,ite_false,dataArgs] <;> rfl

def markDrop (body : Body) (kind dest : UInt64) :=
  if kind &&& abortMask ≠ 0 ∧ body.join = invalid then
    {body with abort_drop := «Body::value» body dest}
  else body

theorem mark_drop (body : Body) (b : SessionBuilder) (kind dest n : UInt64) (ops : U) :
    «$block_Body::operand_values_6» b dest kind n ops body =
      (dataArgs body n ops,markDrop body kind dest,b) := by
  by_cases armed : kind &&& abortMask = 0 <;> by_cases active : body.join = invalid <;>
    simp only [«$block_Body::operand_values_6»,«$block_Body::operand_values_7»,
      «$block_Body::operand_values_8»,«$block_Body::operand_values_9»,
      «$block_Body::operand_values_10»,«$block_Body::operand_values_11»,
      data_arguments,markDrop,← show abortMask = 35184372088832 from rfl,armed,active,
      bne_iff_ne,beq_iff_eq,ne_eq,not_true_eq_false,not_false_eq_true,true_and,false_and,
      Bool.false_eq_true,ite_true,ite_false] <;> rfl

theorem set_location (b : SessionBuilder) (loc : UInt32) :
    set_srcloc b loc = ((),if «Builder::ok» b.raw then
      {b with raw := {b.raw with srcloc := loc}} else b) := by
  cases ok : «Builder::ok» b.raw <;>
    simp only [set_srcloc,«$block_set_srcloc_0»,«Builder::set_srcloc»,
      «$block_Builder::set_srcloc_0»,ok,Bool.not_true,Bool.not_false,
      Bool.false_eq_true,ite_true,ite_false] <;> rfl

def locatedBody (body : Body) (loc : UInt64) :=
  if body.locations ∧ loc ≠ absentOffset then {body with cur_loc := loc} else body

-- The source location the emitter records. Code expanded from a `Realtime`
-- function carries the realtime mark, so the verifier can check it alone.
def markedSource (loc : UInt64) (realtime : Bool) : UInt32 :=
  if realtime then (if loc < 2147483646 then n32 loc else 2147483646) ||| 2147483648 else n32 loc

theorem set_marked (b : SessionBuilder) (loc : UInt64) (realtime : Bool) :
    set_srcloc_marked b loc realtime = set_srcloc b (markedSource loc realtime) := by
  rw [set_location]
  have write (source : UInt32) : («Builder::set_srcloc» b.raw source).2 =
      if «Builder::ok» b.raw then {b.raw with srcloc := source} else b.raw := by
    cases ok : «Builder::ok» b.raw <;>
      simp only [«Builder::set_srcloc»,«$block_Builder::set_srcloc_0»,ok,Bool.not_true,Bool.not_false,
        Bool.false_eq_true,ite_true,ite_false] <;> rfl
  have lift (source : UInt32) :
      ((),{b with raw := («Builder::set_srcloc» b.raw source).2}) =
        ((),if «Builder::ok» b.raw then {b with raw := {b.raw with srcloc := source}} else b) := by
    rw [write]
    split <;> rfl
  have low : (UInt32.ofInt (Int.ofNat (2147483646 : UInt32).toNat)).toUInt64 = 2147483646 := rfl
  unfold set_srcloc_marked markedSource
  cases realtime
  · simp only [«$block_set_srcloc_marked_0»,«$block_set_srcloc_marked_1»,Bool.not_false,
      Bool.false_eq_true,ite_true,ite_false]
    exact lift (n32 loc)
  · by_cases small : loc < 2147483646 <;>
      simp only [«$block_set_srcloc_marked_0»,«$block_set_srcloc_marked_2»,«$block_set_srcloc_marked_3»,
        «$block_set_srcloc_marked_5»,«$block_set_srcloc_marked_6»,«$block_set_srcloc_marked_7»,
        show (UInt64.ofInt (Int.ofNat (2147483646 : UInt32).toNat)) = 2147483646 from rfl,
        small,decide_true,decide_false,Bool.not_true,Bool.false_eq_true,ite_true,ite_false] <;>
      exact lift _

def locatedBuilder (body : Body) (b : SessionBuilder) (loc : UInt64) :=
  if body.locations ∧ loc ≠ absentOffset then
    (set_srcloc b (markedSource loc body.realtime)).2 else b

theorem selected_values (body : Body) (b : SessionBuilder) (kind dest loc n : UInt64) (ops : U) :
    «Body::operand_values» body b kind dest loc n ops =
      (dataArgs body n ops,markDrop (locatedBody body loc) kind dest,locatedBuilder body b loc) := by
  cases enabled : body.locations <;> by_cases missing : loc = absentOffset <;>
    simp only [«Body::operand_values»,«$block_Body::operand_values_0»,«$block_Body::operand_values_1»,
      «$block_Body::operand_values_2»,«$block_Body::operand_values_3»,«$block_Body::operand_values_4»,
      «$block_Body::operand_values_5»,mark_drop,set_marked,locatedBody,locatedBuilder,enabled,
      ← show absentOffset = 18446744073709551615 from rfl,missing,bne_iff_ne,ne_eq,
      Bool.false_eq_true,not_true_eq_false,not_false_eq_true,true_and,false_and,
      ite_true,ite_false] <;> rfl

theorem walk_mode (src : UInt64 → UInt64) (val : UInt64 → Value)
    (n : Nat) (i : UInt64) (body : Body) (b : SessionBuilder) :
    (walk src val n i body b).2.1.optimize = body.optimize ∧
    (walk src val n i body b).2.1.locations = body.locations := by
  induction n generalizing i body b with
  | zero => exact ⟨rfl,rfl⟩
  | succ n ih => exact ih (i+1) (withRead body (src i) (val (src i))) (afterUse b)

theorem receiver_mode (ops : U) (n : Nat) (i : UInt64) (body : Body) :
    (receivers ops n i body).optimize = body.optimize ∧
    (receivers ops n i body).locations = body.locations := by
  induction n generalizing i body with
  | zero => exact ⟨rfl,rfl⟩
  | succ n ih =>
    rw [receivers]
    obtain ⟨opt,enabled⟩ := ih (i+1) (receiveOne body (at64 ops i))
    rw [opt,enabled]
    simp only [receiveOne]
    split <;> exact ⟨rfl,rfl⟩

theorem relayed_mode (a : Request) (kind x y : UInt64) (val : UInt64 → Value) :
    let body := (relayed a kind x y val).2.1
    body.optimize = a.body.optimize ∧ body.locations = a.body.locations := by
  let state := if kind &&& noReadMask = 0 then refreshed a.body a.builder #[x,y] val
               else ((),a.body,a.builder)
  obtain ⟨opt,enabled⟩ := receiver_mode #[x,y] #[x,y].size 0 state.2.1
  change (receivers #[x,y] #[x,y].size 0 state.2.1).optimize = _ ∧
    (receivers #[x,y] #[x,y].size 0 state.2.1).locations = _
  rw [opt,enabled]
  unfold state
  split
  · apply walk_mode
  · exact ⟨rfl,rfl⟩

theorem walk_realtime (src : UInt64 → UInt64) (val : UInt64 → Value)
    (n : Nat) (i : UInt64) (body : Body) (b : SessionBuilder) :
    (walk src val n i body b).2.1.realtime = body.realtime := by
  induction n generalizing i body b with
  | zero => rfl
  | succ n ih => exact ih (i+1) (withRead body (src i) (val (src i))) (afterUse b)

theorem receiver_realtime (ops : U) (n : Nat) (i : UInt64) (body : Body) :
    (receivers ops n i body).realtime = body.realtime := by
  induction n generalizing i body with
  | zero => rfl
  | succ n ih =>
    rw [receivers,ih (i+1) (receiveOne body (at64 ops i))]
    simp only [receiveOne]
    split <;> rfl

theorem relayed_realtime (a : Request) (kind x y : UInt64) (val : UInt64 → Value) :
    (relayed a kind x y val).2.1.realtime = a.body.realtime := by
  let state := if kind &&& noReadMask = 0 then refreshed a.body a.builder #[x,y] val
               else ((),a.body,a.builder)
  change (receivers #[x,y] #[x,y].size 0 state.2.1).realtime = _
  rw [receiver_realtime]
  unfold state
  split
  · apply walk_realtime
  · rfl

structure HeaderWords where
  kind : UInt64
  dest : UInt64
  loc : UInt64

def beforePacket (a : Request) (flags : HeaderWords) (val : UInt64 → Value) (x y : UInt64) :=
  locatedBuilder a.body (relayed a flags.kind x y val).2.2 flags.loc

theorem packet_inputs (s : Transport) (a : Request) (flags : HeaderWords)
    (val : UInt64 → Value) (x y : UInt64) (current : Current a flags.kind x y val) :
    let out := relayed a flags.kind x y val
    let next := markDrop (locatedBody out.2.1 flags.loc) flags.kind flags.dest
    Stable (fun n => resolving s n a.body a.builder flags.kind #[x,y])
      (fun n => «Body::resolve_operands$fuel» n a.body a.builder flags.kind #[x,y]) out ∧
    «Body::operand_values» out.2.1 out.2.2 flags.kind flags.dest flags.loc 2 #[x,y] =
      ((actualValue a val x,actualValue a val y,⟨invalid⟩),next,beforePacket a flags val x y) ∧
    next.optimize = a.body.optimize := by
  intro out next
  obtain ⟨stable,values⟩ := resolve_values s a flags.kind x y val current
  obtain ⟨opt,enabled⟩ := relayed_mode a flags.kind x y val
  change out.2.1.optimize = _ at opt
  change out.2.1.locations = _ at enabled
  refine ⟨stable,?_,?_⟩
  · rw [selected_values]
    have pair : dataArgs out.2.1 2 #[x,y] =
        (actualValue a val x,actualValue a val y,⟨invalid⟩) := by
      change («Body::value» out.2.1 x,«Body::value» out.2.1 y,Value.mk invalid) = _
      unfold out
      rw [values x (Or.inl rfl),values y (Or.inr rfl)]
    rw [pair]
    unfold beforePacket locatedBuilder
    rw [enabled,show out.2.1.realtime = a.body.realtime from relayed_realtime a flags.kind x y val]
  · have loc : (locatedBody out.2.1 flags.loc).optimize = out.2.1.optimize := by
      unfold locatedBody
      split <;> rfl
    unfold next markDrop
    split <;> exact loc.trans opt

def fetchRequest (i : Index) (p : Place) (a : Request) :=
  {a with inst := «Program::inst» i.program (targetInst i p)}

-- These are the equations once the stream has reached INST_PLANNED.
-- They include replay without register reads and updates to the
-- source location, destination metadata and receiver overrides.
def resolvedAt (s : Transport) (i : Index) (p : Place) (a : Request)
    (flags : HeaderWords) (gen : Seeds) (k : Nat) :=
  let data := streamAt s i p (fetchRequest i p a) k
  let r := resolving s k a.body a.builder flags.kind data.2.2
  let args := «Body::operand_values» r.2.1 r.2.2 flags.kind flags.dest flags.loc data.1 data.2.2
  packetAt gen k args.2.2 data.2.1 args.2.1.optimize args.1.1 args.1.2.1

noncomputable def resolvedFuel (i : Index) (p : Place) (a : Request) (flags : HeaderWords)
    (k : Nat) : Option (Value × SessionBuilder × Words) := do
  let data ← streamFuel i p (fetchRequest i p a) k
  let r ← «Body::resolve_operands$fuel» k a.body a.builder flags.kind data.2.2
  let args := «Body::operand_values» r.2.1 r.2.2 flags.kind flags.dest flags.loc data.1 data.2.2
  «planned_packet$fuel» k args.2.2 data.2.1 args.2.1.optimize args.1.1 args.1.2.1

theorem resolved_dispatch (s : Transport) (i : Index) (p : Place) (a : Request)
    (flags : HeaderWords) (gen : Seeds) (val : UInt64 → Value) (key : UInt32) (x y code arg : UInt64)
    (ok : RowInputs i p a key x y) (current : Current a flags.kind x y val)
    (selected : «Ops::word_request» p.ops key true = some (code,arg))
    (pos : Positioned i p key)
    (move : Transferred s.copy p.ops p.plan p.later (operandPlace p x y).words p.fi p.bi p.ii
      key code arg)
    (out : Value × SessionBuilder × Words)
    (packetRun :
      let b := beforePacket a flags val x y
      let words := packet (operandPlace p x y).words p.after code arg wordKind
      let opt := a.body.optimize
      Stable (fun n => packetAt gen n b words opt (actualValue a val x) (actualValue a val y))
        (fun n => «planned_packet$fuel» n b words opt (actualValue a val x) (actualValue a val y)) out) :
    Stable (resolvedAt s i p a flags gen) (resolvedFuel i p a flags) out := by
  have req : fetchRequest i p a = a := by
    unfold fetchRequest
    rw [load_row i p a key x y ok]
  obtain ⟨q,wire⟩ := stream_exact s i p a key x y code arg ok selected pos move
  obtain ⟨⟨r,read⟩,args,mode⟩ := packet_inputs s a flags val x y current
  obtain ⟨u,finish⟩ := packetRun
  refine ⟨max q (max r u),?_⟩
  intro k hk
  obtain ⟨aa,ab⟩ := wire k (by omega)
  obtain ⟨ba,bb⟩ := read k (by omega)
  simp only [resolvedAt,resolvedFuel,req,aa,ab,Option.bind_eq_bind,Option.bind_some,ba,bb,args,mode]
  exact finish k (by omega)

theorem cleared_slots (s : Ssa) (slots : TwoSlots s) : TwoSlots (cleared s) := by
  have shape := slots.ready.shape
  refine ⟨⟨⟨shape.aligned,shape.power,shape.spare⟩,?_,slots.ready.growth⟩,slots.range,slots.spare⟩
  intro p valid live
  have found : find (cleared s) (slotKey s p) = find s (slotKey s p) :=
    seek_keys (s := cleared s) (t := s) rfl _ _ _ _
  exact found.trans (slots.ready.indexed p valid live)

theorem read_space (b : SessionBuilder) (free : Space b) (ready : Ready b.raw)
    (ok : Writable b.raw) : Space (afterUse b) := by
  have ssa := (ensure_ready b.raw ok ready).2.2.1
  have vars := (ensured_types b.raw).1
  change Space {b with raw := settled (ensure b.raw)}
  constructor
  · change (ensure b.raw).ssa.call_kind.size = 0
    rw [ssa,free.idle]
  · change (ensure b.raw).ssa.results.size < 2^64
    rw [ssa]
    exact free.stack
  · change TwoSlots (cleared (ensure b.raw).ssa)
    rw [ssa]
    exact cleared_slots _ free.slots
  · change (ensure b.raw).var_types.size+1 < invalid.toNat
    rw [vars]
    exact free.room

def Preserved (b c : SessionBuilder) : Prop := KeptWords b c ∧ Space c

theorem unchanged (b : SessionBuilder) (free : Space b) (ready : Ready b.raw)
    (ok : Writable b.raw) : Preserved b b :=
  ⟨⟨Kept.self _,rfl,rfl,rfl,ready,ok,rfl⟩,free⟩

theorem walk_preserves (src : UInt64 → UInt64) (val : UInt64 → Value)
    (n : Nat) (i : UInt64) (body : Body) (b : SessionBuilder)
    (free : Space b) (ready : Ready b.raw) (ok : Writable b.raw) :
    Preserved b (walk src val n i body b).2.2 := by
  induction n generalizing i body b with
  | zero => exact unchanged b free ready ok
  | succ n ih =>
    have first := kept_after b ready ok
    have next := ih (i+1) (withRead body (src i) (val (src i))) (afterUse b)
      (read_space b free ready ok) first.ready first.writable
    exact ⟨first.trans next.1,next.2⟩

theorem location_preserves (body : Body) (b : SessionBuilder) (loc : UInt64)
    (free : Space b) (ready : Ready b.raw) (ok : Writable b.raw) :
    Preserved b (locatedBuilder body b loc) := by
  have active := (ready_iff b.raw (by rw [ready.1]; decide)).mpr ready
  unfold locatedBuilder
  split
  · rw [set_location,active]
    exact ⟨⟨Kept.self _,rfl,rfl,rfl,⟨ready.1,ready.2⟩,⟨ok.position,ok.openBlock,ok.fits⟩,rfl⟩,
      ⟨free.idle,free.stack,free.slots,free.room⟩⟩
  · exact unchanged b free ready ok

theorem packet_preserves (a : Request) (flags : HeaderWords) (val : UInt64 → Value) (x y : UInt64)
    (free : Space a.builder) (ready : Ready a.builder.raw) (ok : Writable a.builder.raw) :
    Preserved a.builder (beforePacket a flags val x y) := by
  have before : Preserved a.builder (relayed a flags.kind x y val).2.2 := by
    unfold relayed
    split
    · exact walk_preserves _ val _ _ _ _ free ready ok
    · exact unchanged _ free ready ok
  have after := location_preserves a.body _ flags.loc before.2 before.1.ready before.1.writable
  exact ⟨before.1.trans after.1,after.2⟩

theorem resolved_word (t : Transport) (i : Index) (p : Place) (a : Request) (flags : HeaderWords) (s : Seeds)
    (val : UInt64 → Value) (j k : UInt64) (wrapping : Bool) (op : WordOp)
    (symbols : Unshadowed p.ops wrapping op)
    (ok : RowInputs i p a (spelling p.ops wrapping op) j k)
    (pos : Positioned i p (spelling p.ops wrapping op)) (live : Current a flags.kind j k val)
    (env : UInt32 → UInt64) (l r : UInt64) :
    let x := actualValue a val j
    let y := actualValue a val k
    Space a.builder → Available (state a.builder env) 1 →
    SSAWord (state a.builder env) x.id l → SSAWord (state a.builder env) y.id r →
    ∃ out, Stable (resolvedAt t i p a flags s) (resolvedFuel i p a flags)
      (out.1,out.2,past (operandPlace p j k) binaryPlan.toUInt64 (request op)) ∧
      is_invalid out.1 = false ∧ out.2.helpers = a.builder.helpers ∧
      out.2.raw.position = a.builder.raw.position ∧ observeWord env (unpack out) = WordOp.value l r op := by
  intro x y initial available lhs rhs
  let b := beforePacket a flags val j k
  have saved := packet_preserves a flags val j k initial available.ready available.writable
  have free : Space b := saved.2
  have room := kept_room saved.1 env available
  have left := kept_value saved.1 env lhs
  have right := kept_value saved.1 env rhs
  have selected := producer_word p.ops wrapping op symbols
  have moved := transfer_word t.copy p.ops wrapping op symbols p.plan p.later (operandPlace p j k).words
    p.fi p.bi p.ii pos.fits
  have space : (operandPlace p j k).words.size+3 < 2^64 := by
    simp only [operandPlace,Array.size_append]
    change p.words.size+3+3 < 2^64
    exact ok.space
  obtain ⟨out,run,valid,helpers,same,answer⟩ :=
    packet_word s b free env room op x y l r left right a.body.optimize
      (operandPlace p j k).words p.after space
  exact ⟨out,
    resolved_dispatch t i p a flags s val _ _ _ _ _ ok live selected pos moved _ run,
    valid,helpers.trans saved.1.helpers,same.trans saved.1.position,answer⟩

theorem resolved_guard (t : Transport) (i : Index) (p : Place) (a : Request) (flags : HeaderWords) (s : Seeds)
    (val : UInt64 → Value) (j k : UInt64) (op : GuardOp)
    (symbols : GuardSymbol p.ops op)
    (ok : RowInputs i p a (guardKey p.ops op) j k)
    (pos : Positioned i p (guardKey p.ops op)) (live : Current a flags.kind j k val)
    (env : UInt32 → UInt64) (l r : UInt64) :
    let b := beforePacket a flags val j k
    let x := actualValue a val j
    let y := actualValue a val k
    Space a.builder → Available (state a.builder env) 2 →
    SSAWord (state a.builder env) x.id l → SSAWord (state a.builder env) y.id r →
    ∃ last cmp ext, Inputs s b last x y a.body.optimize ∧
      Generated last.raw (compareData last.raw op.code x.id) #[x.id,y.id]
        (truthy («Builder::ty_of» last.raw x.id)) cmp ∧
      Generated cmp.2 (row convertCat extendUnsigned scalar64) #[cmp.1] scalar64 ext ∧
      Stable (resolvedAt t i p a flags s) (resolvedFuel i p a flags)
        ((combine last ext).1,(combine last ext).2,past (operandPlace p j k) comparePlan.toUInt64 op.tag) ∧
      is_invalid (combine last ext).1 = false ∧
      last.helpers = a.builder.helpers ∧ ext.2.position = a.builder.raw.position ∧
      readComparison env cmp (combine last ext) = some (asWord (GuardOp.test l r op)) := by
  intro b x y initial available lhs rhs
  have saved := packet_preserves a flags val j k initial available.ready available.writable
  have free : Space b := saved.2
  have room := kept_room saved.1 env available
  have left := kept_value saved.1 env lhs
  have right := kept_value saved.1 env rhs
  have selected := producer_guard p.ops op symbols
  have moved := transfer_guard t.copy p.ops op symbols p.plan p.later (operandPlace p j k).words
    p.fi p.bi p.ii pos.fits
  have space : (operandPlace p j k).words.size+3 < 2^64 := by
    simp only [operandPlace,Array.size_append]
    change p.words.size+3+3 < 2^64
    exact ok.space
  obtain ⟨last,cmp,ext,inputs,generated,wide,run,valid,helpers,same,answer⟩ :=
    packet_guard s b free env room op x y l r left right a.body.optimize
      (operandPlace p j k).words p.after space
  exact ⟨last,cmp,ext,inputs,generated,wide,
    resolved_dispatch t i p a flags s val _ _ _ _ _ ok live selected pos moved _ run,
    valid,helpers.trans saved.1.helpers,same.trans saved.1.position,answer⟩

end Resumption.Vesper.Scalar
