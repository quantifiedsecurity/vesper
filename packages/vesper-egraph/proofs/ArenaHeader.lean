namespace Resumption.Vesper.Scalar
open ResumeEquations Transfer Temporaries

abbrev plannedKind : UInt64 := 1
abbrev wordLane : UInt64 := 1
abbrev maxSource : UInt64 := 4294967294
abbrev neverMask : UInt64 := 1099511627776
abbrev replayMask : UInt64 := 4398046511104
abbrev onlyMask : UInt64 := 8796093022208

theorem select_binary (offset lane previous : UInt64) :
    select_planned_binary offset lane previous =
      if offset ≠ absentOffset ∧ lane = wordLane then (true,plannedKind) else (false,previous) := by
  by_cases missed : offset = absentOffset <;> by_cases allowed : lane = wordLane <;>
    simp only [select_planned_binary,«$block_select_planned_binary_0»,
      «$block_select_planned_binary_1»,«$block_select_planned_binary_2»,
      «$block_select_planned_binary_3»,← show absentOffset = 18446744073709551615 from rfl,
      ← show wordLane = 1 from rfl,bne_iff_ne,beq_iff_eq,ne_eq,missed,allowed,
      not_true_eq_false,not_false_eq_true,true_and,false_and,ite_true,ite_false] <;> rfl

theorem source_clamp (start stop : UInt64) :
    source_location start stop =
      if stop = 0 then absentOffset else if start > maxSource then maxSource else start := by
  by_cases empty : stop = 0 <;> by_cases over : start > maxSource <;>
    simp only [source_location,«$block_source_location_0»,«$block_source_location_2»,
      ← show maxSource = 4294967294 from rfl,beq_iff_eq,empty,over,decide_true,
      decide_false,Bool.false_eq_true,ite_true,ite_false] <;> rfl

theorem source_available (start stop : UInt64) (span : stop ≠ 0) :
    (source_location start stop).toNat < invalid.toNat := by
  rw [source_clamp,ite_eq_right span]
  split
  · decide
  · rename_i small
    have h : start ≤ maxSource := by
      rw [UInt64.le_iff_toNat_le]
      rw [gt_iff_lt,UInt64.lt_iff_toNat_lt] at small
      omega
    exact Nat.lt_of_le_of_lt (UInt64.le_iff_toNat_le.mp h) (by decide)

def classify (kind dest post loc : UInt64) : InstHeader :=
  let tag := kind &&& (neverMask-1)
  ⟨kind,kind &&& neverMask != 0,kind &&& replayMask != 0,kind &&& onlyMask != 0,
    tag,dest,post,loc,tag == plannedKind⟩

theorem write_header (kind dest post loc : UInt64) (before : U) :
    append_inst_header kind dest post loc before = ((),before ++ #[kind,dest,post,loc]) := by
  simp only [append_inst_header,«$block_append_inst_header_0»,Array.push_eq_append,Array.append_assoc]
  rfl

-- All four words are read from the same physical stream. Bits above
-- the kind field are retained for the replay and no-read paths.
theorem read_header (kind dest post loc : UInt64) (before after : U)
    (fits : before.size+4 < 2^64) :
    let written := (append_inst_header kind dest post loc before).2
    read_inst_header ⟨written ++ after,before.size.toUInt64⟩ =
      (classify kind dest post loc,⟨written ++ after,written.size.toUInt64⟩) := by
  have h : before.size.toUInt64.toNat = before.size := Nat.mod_eq_of_lt (by omega)
  have h1 : (before.size.toUInt64+1).toNat = before.size+1 := by
    rw [UInt64.toNat_add,h,UInt64.toNat_one,Nat.mod_eq_of_lt (by omega)]
  have h2 : (before.size.toUInt64+1+1).toNat = before.size+2 := by
    rw [UInt64.toNat_add,h1,UInt64.toNat_one,Nat.mod_eq_of_lt (by omega)]
  have h3 : (before.size.toUInt64+1+1+1).toNat = before.size+3 := by
    rw [UInt64.toNat_add,h2,UInt64.toNat_one,Nat.mod_eq_of_lt (by omega)]
  have h4 : before.size.toUInt64+1+1+1+1 = (before.size+4).toUInt64 := by
    apply UInt64.toNat_inj.mp
    rw [UInt64.toNat_add,h3,UInt64.toNat_one,Nat.mod_eq_of_lt fits]
    exact (Nat.mod_eq_of_lt fits).symm
  have read (i : Nat) (hi : i < 4) :
      (before ++ #[kind,dest,post,loc] ++ after)[before.size+i]? = #[kind,dest,post,loc][i]? := by
    rw [Array.getElem?_append_left (by simp; omega),Array.getElem?_append_right (by omega)]
    simp
  have zero := read 0 (by decide)
  rw [Nat.add_zero] at zero
  simp only [write_header,read_inst_header,«$block_read_inst_header_0»,«Words::next»,
    «$block_Words::next_0»,Id.run,pure,«Words::arg»,«$block_Words::arg_0»,h,h1,h2,h3,h4,
    zero,read 1 (by decide),read 2 (by decide),read 3 (by decide),Array.size_append]
  rfl

def instructionDest (a : Request) := «Header::value_index» a.header (wideId a.inst.dest)

def instructionLoc (a : Request) := source_location a.inst.s0 a.inst.s1

def instructionPlace (p : Place) (a : Request) (post : UInt64) :=
  {p with words := (append_inst_header plannedKind (instructionDest a) post (instructionLoc a) p.words).2}

def instructionFlags (h : InstHeader) : HeaderWords := ⟨h.kind_word,h.dest,h.location⟩

def plannedFlags (a : Request) : HeaderWords := ⟨plannedKind,instructionDest a,instructionLoc a⟩

def rawHeader (p : Place) (a : Request) (post x y code arg : UInt64) :=
  let w := past (operandPlace (instructionPlace p a post) x y) code arg
  read_inst_header ⟨w.args,p.words.size.toUInt64⟩

theorem planned_header (p : Place) (a : Request) (post x y code arg : UInt64)
    (fits : p.words.size + 4 < 2^64) :
    let pre := instructionPlace p a post
    let stream := past (operandPlace pre x y) code arg
    rawHeader p a post x y code arg =
      (⟨plannedKind,false,false,false,plannedKind,instructionDest a,post,instructionLoc a,true⟩,
       ⟨stream.args,pre.words.size.toUInt64⟩) := by
  have read := read_header plannedKind (instructionDest a) post (instructionLoc a)
    p.words (#[2,x,y] ++ #[code,arg,wordKind] ++ p.after) fits
  simp only [rawHeader,past,instructionPlace,operandPlace,Array.append_assoc] at read ⊢
  exact read

theorem destination_index (a : Request) (fits : a.header.index.size < 2^64) :
    let cell := lookup a.header.index (wideId a.inst.dest)
    instructionDest a = if cell = 0 then absentOffset else cell-1 := by
  simp [instructionDest,«Header::value_index»,table_read _ _ fits,absentOffset]
  split <;> rfl

theorem header_position (i : Index) (p : Place) (a : Request) (post : UInt64)
    (key : UInt32) (pos : Positioned i p key) : Positioned i (instructionPlace p a post) key :=
  ⟨pos.aligned,pos.complete,pos.ordered,pos.valid,pos.bounded,pos.last⟩

theorem header_inputs (i : Index) (p : Place) (a : Request) (post : UInt64)
    (key : UInt32) (x y : UInt64) (ok : RowInputs i p a key x y)
    (room : p.words.size + 10 < 2^64) : RowInputs i (instructionPlace p a post) a key x y := by
  refine ⟨ok.row,ok.symbol,ok.index,ok.left,ok.right,ok.first,ok.second,?_⟩
  simp only [instructionPlace,write_header,Array.size_append]
  exact room

def chooseKind (s : Transport) (i : Index) (p : Place) (key : UInt32)
    (lane previous : UInt64) (k : Nat) :=
  let row := locate s.index (mapAt i p key) i.start i.stop (targetInst i p) k
  select_planned_binary row.2 lane previous

noncomputable def chooseFuel (i : Index) (p : Place) (key : UInt32)
    (lane previous : UInt64) (k : Nat) : Option (Bool × UInt64) := do
  let row ← locationFuel (mapAt i p key) i.start i.stop (targetInst i p) k
  pure (select_planned_binary row.2 lane previous)

theorem selected_kind (s : Transport) (i : Index) (p : Place) (key : UInt32)
    (previous code arg : UInt64) (selected : «Ops::word_request» p.ops key true = some (code,arg))
    (pos : Positioned i p key) :
    Stable (chooseKind s i p key wordLane previous) (chooseFuel i p key wordLane previous)
      (true,plannedKind) := by
  obtain ⟨q,read⟩ := selected_index s.index i p key code arg selected pos
  have present : p.plan.size.toUInt64 ≠ absentOffset := by
    intro h
    have limit := pos.fits
    have len : p.plan.size.toUInt64.toNat = p.plan.size := Nat.mod_eq_of_lt (by omega)
    rw [h] at len
    change 18446744073709551615 = _ at len
    omega
  refine ⟨q,?_⟩
  intro k hk
  obtain ⟨a,b⟩ := read k hk
  simp only [chooseKind,chooseFuel,a,b,Option.bind_eq_bind,Option.bind_some,select_binary,
    ne_eq,present,not_false_eq_true,and_self,ite_true]
  exact ⟨trivial,rfl⟩

theorem missing_kind (s : Transport) (i : Index) (p : Place) (key : UInt32)
    (n : Nat) (lane previous : UInt64)
    (span : i.start.toNat + 6*n = i.stop.toNat)
    (none : Absent (mapAt i p key) (targetInst i p-firstInst i) n i.start) :
    Stable (chooseKind s i p key lane previous) (chooseFuel i p key lane previous)
      (false,previous) := by
  obtain ⟨q,read⟩ := locate_miss s.index (mapAt i p key) n i.start i.stop (targetInst i p) span none
  refine ⟨q,?_⟩
  intro k hk
  obtain ⟨a,b⟩ := read k (by omega)
  simp only [chooseKind,chooseFuel,a,b,Option.bind_eq_bind,Option.bind_some,select_binary,
    ne_eq,not_true_eq_false,false_and,ite_false]
  exact ⟨trivial,rfl⟩

def decodedFlags (p : Place) (a : Request) (post x y code arg : UInt64) :=
  instructionFlags (rawHeader p a post x y code arg).1

-- Use one instruction stream for kind selection, header, operand words
-- and the plan packet. The ordinary binary writer sets no replay flags.
structure InstructionTrace (s : Transport) (i : Index) (p : Place) (a : Request)
    (key : UInt32) (post x y code arg : UInt64) : Prop where
  choice : ∀ previous, Stable (chooseKind s i p key wordLane previous)
    (chooseFuel i p key wordLane previous) (true,plannedKind)
  dest : instructionDest a ≠ absentOffset
  span : a.inst.s1 ≠ 0 → (instructionLoc a).toNat < invalid.toNat
  dispatch : let h := (rawHeader p a post x y code arg).1
    h.planned = true ∧ h.kind = plannedKind ∧ h.refresh_only = false ∧ h.never_call = false ∧
    h.replayed = false ∧ h.post = post
  flags : decodedFlags p a post x y code arg = plannedFlags a
  cursor : let pre := instructionPlace p a post
    (rawHeader p a post x y code arg).2 =
      ⟨(past (operandPlace pre x y) code arg).args,pre.words.size.toUInt64⟩
  packetRead : let pre := instructionPlace p a post
    Stable (streamAt s i pre a) (streamFuel i pre a)
      ((2,#[x,y]),packet (operandPlace pre x y).words pre.after code arg wordKind)

theorem instruction_trace (s : Transport) (i : Index) (p : Place) (a : Request)
    (key : UInt32) (post x y code arg : UInt64) (ok : RowInputs i p a key x y)
    (dest : instructionDest a ≠ absentOffset) (room : p.words.size+10 < 2^64)
    (selected : «Ops::word_request» p.ops key true = some (code,arg))
    (pos : Positioned i p key)
    (move : Transferred s.copy p.ops p.plan p.later (operandPlace (instructionPlace p a post) x y).words
      p.fi p.bi p.ii key code arg) :
    InstructionTrace s i p a key post x y code arg := by
  have head := planned_header p a post x y code arg (by omega)
  refine ⟨fun prev => selected_kind s i p key prev code arg selected pos,dest,
    source_available _ _,?_,?_,?_,?_⟩
  · rw [head]
    exact ⟨rfl,rfl,rfl,rfl,rfl,rfl⟩
  · rw [decodedFlags,head]
    rfl
  · rw [head]
  · exact stream_exact s i (instructionPlace p a post) a key x y code arg
      (header_inputs i p a post key x y ok room) selected (header_position i p a post key pos) move

theorem planned_read (a : Request) (val : UInt64 → Value) (j k : UInt64) (live : LiveInputs a val j k) :
    Current a (plannedFlags a).kind j k val := by
  simp only [Current,plannedFlags,show plannedKind &&& noReadMask = 0 from by decide,ite_true]
  exact live

theorem instruction_word (t : Transport) (i : Index) (p : Place) (a : Request)
    (post : UInt64) (s : Seeds) (val : UInt64 → Value) (j k : UInt64)
    (wrapping : Bool) (op : WordOp) (symbols : Unshadowed p.ops wrapping op)
    (ok : RowInputs i p a (spelling p.ops wrapping op) j k)
    (pos : Positioned i p (spelling p.ops wrapping op))
    (dest : instructionDest a ≠ absentOffset) (room : p.words.size + 10 < 2^64)
    (live : LiveInputs a val j k) (env : UInt32 → UInt64) (l r : UInt64) :
    let pre := instructionPlace p a post
    let flags := decodedFlags p a post j k binaryPlan.toUInt64 (request op)
    let x := actualValue a val j
    let y := actualValue a val k
    Space a.builder → Available (state a.builder env) 1 →
    SSAWord (state a.builder env) x.id l → SSAWord (state a.builder env) y.id r →
    InstructionTrace t i p a (spelling p.ops wrapping op) post j k binaryPlan.toUInt64 (request op) ∧
    ∃ out, Stable (resolvedAt t i pre a flags s) (resolvedFuel i pre a flags)
      (out.1,out.2,past (operandPlace pre j k) binaryPlan.toUInt64 (request op)) ∧
      is_invalid out.1 = false ∧ out.2.helpers = a.builder.helpers ∧
      out.2.raw.position = a.builder.raw.position ∧ observeWord env (unpack out) = WordOp.value l r op := by
  intro pre flags x y initial capacity lhs rhs
  have move := transfer_word t.copy p.ops wrapping op symbols p.plan p.later
    (operandPlace pre j k).words p.fi p.bi p.ii pos.fits
  have trace := instruction_trace t i p a _ post j k _ _ ok dest room
    (producer_word p.ops wrapping op symbols) pos move
  refine ⟨trace,?_⟩
  have applyFlags : flags = plannedFlags a := trace.flags
  rw [applyFlags]
  exact resolved_word t i pre a (plannedFlags a) s val j k wrapping op symbols
    (header_inputs i p a post _ j k ok room) (header_position i p a post _ pos)
    (planned_read a val j k live) env l r initial capacity lhs rhs

theorem instruction_guard (t : Transport) (i : Index) (p : Place) (a : Request)
    (post : UInt64) (s : Seeds) (val : UInt64 → Value) (j k : UInt64)
    (op : GuardOp) (symbols : GuardSymbol p.ops op)
    (ok : RowInputs i p a (guardKey p.ops op) j k)
    (pos : Positioned i p (guardKey p.ops op))
    (dest : instructionDest a ≠ absentOffset) (room : p.words.size + 10 < 2^64)
    (live : LiveInputs a val j k) (env : UInt32 → UInt64) (l r : UInt64) :
    let pre := instructionPlace p a post
    let flags := decodedFlags p a post j k comparePlan.toUInt64 op.tag
    let x := actualValue a val j
    let y := actualValue a val k
    Space a.builder → Available (state a.builder env) 2 →
    SSAWord (state a.builder env) x.id l → SSAWord (state a.builder env) y.id r →
    InstructionTrace t i p a (guardKey p.ops op) post j k comparePlan.toUInt64 op.tag ∧
    ∃ last cmp ext, Inputs s (beforePacket a flags val j k) last x y a.body.optimize ∧
      Generated last.raw (compareData last.raw op.code x.id) #[x.id,y.id]
        (truthy («Builder::ty_of» last.raw x.id)) cmp ∧
      Generated cmp.2 (row convertCat extendUnsigned scalar64) #[cmp.1] scalar64 ext ∧
      Stable (resolvedAt t i pre a flags s) (resolvedFuel i pre a flags)
        ((combine last ext).1,(combine last ext).2,past (operandPlace pre j k) comparePlan.toUInt64 op.tag) ∧
      is_invalid (combine last ext).1 = false ∧
      last.helpers = a.builder.helpers ∧ ext.2.position = a.builder.raw.position ∧
      readComparison env cmp (combine last ext) = some (asWord (GuardOp.test l r op)) := by
  intro pre flags x y initial capacity lhs rhs
  have move := transfer_guard t.copy p.ops op symbols p.plan p.later
    (operandPlace pre j k).words p.fi p.bi p.ii pos.fits
  have trace := instruction_trace t i p a _ post j k _ _ ok dest room
    (producer_guard p.ops op symbols) pos move
  refine ⟨trace,?_⟩
  have applyFlags : flags = plannedFlags a := trace.flags
  rw [applyFlags]
  exact resolved_guard t i pre a (plannedFlags a) s val j k op symbols
    (header_inputs i p a post _ j k ok room) (header_position i p a post _ pos)
    (planned_read a val j k live) env l r initial capacity lhs rhs

end Resumption.Vesper.Scalar
