namespace Resumption.Vesper.Scalar
open ResumeEquations Transfer Temporaries

-- The value index is one-based, with zero reserved for an absent SSA
-- value. Index a+0 is the symbol. The following two cells are operands.
def operandIndex (h : Header) (p : Program) (cell : UInt64) :=
  let idx := lookup h.index (lookup p.ops cell)
  if idx = 0 then absentOffset else idx - 1

theorem operand_index (h : Header) (p : Program) (cell : UInt64)
    (fits : h.index.size < 2^64) :
    «Header::value_index» h («Program::op» p cell) = operandIndex h p cell := by
  have read : «Program::op» p cell = lookup p.ops cell := by
    simp only [«Program::op»,«$block_Program::op_0»,u64_at,«$block_u64_at_0»,Id.run,pure,lookup]
    cases p.ops[cell.toNat]? <;> rfl
  simp [read,«Header::value_index»,table_read _ _ fits,operandIndex,absentOffset]
  split <;> rfl

theorem operand_pair (h : Header) (p : Program) (i : InstRow) (ops : U)
    (fits : h.index.size < 2^64) :
    let x := operandIndex h p (i.a+1)
    let y := operandIndex h p (i.a+2)
    «Header::binary_operands» h p i ops =
      if x = absentOffset then (false,ops.push x) else
      (y != absentOffset,(ops.push x).push y) := by
  simp [«Header::binary_operands»,«Header::push_operand»,operand_index h p _ fits,
    inc,add,absentOffset]
  split <;> simp_all

abbrev WriteLoop := UInt64 → UInt64 → U → U → Unit × U
abbrev DecodeLoop := UInt64 → UInt64 → UInt64 → U → Words → UInt64 × Words × U

def writeSteps (base : WriteLoop) : Nat → WriteLoop
  | 0 => base
  | n+1 => openWriteOps1 (writeSteps base n)

def decodeSteps (base : DecodeLoop) : Nat → DecodeLoop
  | 0 => base
  | n+1 => openReadOps1 (decodeSteps base n)

theorem operand_write (base : WriteLoop) (before : U) (x y : UInt64) :
    Stable (fun n => openWriteOps (writeSteps base n) #[x,y] before)
      (fun n => «append_operands$fuel» n #[x,y] before)
      ((),before ++ #[2,x,y]) := by
  refine ⟨10,?_⟩
  intro k hk
  obtain ⟨f,h⟩ := Nat.exists_eq_add_of_le hk
  rw [Nat.add_comm] at h
  subst k
  exact ⟨rfl,rfl⟩

theorem operand_decode (base : DecodeLoop) (ops : U) (w : Words) (x y : UInt64)
    (input : header w = (2,x,y)) :
    Stable (fun n => openReadOps (decodeSteps base n) w ops)
      (fun n => «operand_words$fuel» n w ops)
      (2,advance w,(ops.push x).push y) := by
  refine ⟨10,?_⟩
  intro k hk
  obtain ⟨f,h⟩ := Nat.exists_eq_add_of_le hk
  rw [Nat.add_comm] at h
  subst k
  simp only [header,«Words::next»,«$block_Words::next_0»,Id.run,pure,Prod.mk.injEq] at input
  obtain ⟨count,rfl,rfl⟩ := input
  simp only [openReadOps,«operand_words$fuel»,«$block_operand_words_0$fuel»,
    «Words::next»,«$block_Words::next_0»,Id.run,pure,count]
  exact ⟨rfl,rfl⟩

-- No restrictions on either surrounding stream. The physical decoder
-- returns the exact pair and starts planned_packet at the next word.
theorem operand_roundtrip (writer : WriteLoop) (reader : DecodeLoop)
    (before after : U) (x y : UInt64) (fits : before.size + 3 < 2^64) :
    ∃ encoded : U,
      Stable (fun n => openWriteOps (writeSteps writer n) #[x,y] before)
        (fun n => «append_operands$fuel» n #[x,y] before) ((),encoded) ∧
      encoded = before ++ #[2,x,y] ∧
      Stable (fun n => openReadOps (decodeSteps reader n) ⟨encoded ++ after,before.size.toUInt64⟩ #[])
        (fun n => «operand_words$fuel» n ⟨encoded ++ after,before.size.toUInt64⟩ #[])
        (2,⟨encoded ++ after,encoded.size.toUInt64⟩,#[x,y]) := by
  refine ⟨_,operand_write writer before x y,rfl,?_⟩
  have read := operand_decode reader #[] _ _ _ (header_exact before after 2 x y fits)
  rw [cursor_after _ _ _ _ _ fits] at read
  rw [Array.size_append]
  exact read

abbrev TagLoop := UInt64 → Body → UInt32 → UInt64

def tagSteps (base : TagLoop) : Nat → TagLoop
  | 0 => base
  | n+1 => openTags1 (tagSteps base n)

def tagAt (base : TagLoop) (n : Nat) := openTags (tagSteps base n)

def wideId (id : UInt32) := UInt64.ofInt (Int.ofNat id.toNat)

-- Records are appended in pairs. Search from the newest matching id,
-- including the case of several previous assignments to that id.
def latestTag (tags : U) (id : UInt32) : Nat → UInt64
  | 0 => 0
  | n+1 => if at64 tags (2*n).toUInt64 = wideId id then at64 tags ((2*n).toUInt64+1)
           else latestTag tags id n

theorem tag_scan (base : TagLoop) (body : Body) (id : UInt32) (n : Nat)
    (fits : 2*n < 2^64) (depth fuel : Nat) (enough : n+1 ≤ depth) (time : 5*n+3 ≤ fuel) :
    tagSteps base depth (2*n).toUInt64 body id = latestTag body.tag_records id n ∧
    «$block_Body::tag_record_1$fuel» fuel (2*n).toUInt64 body id =
      some (latestTag body.tag_records id n) := by
  induction n generalizing depth fuel with
  | zero =>
    obtain _|k := depth
    · omega
    obtain ⟨f,h⟩ := Nat.exists_eq_add_of_le (show 3 ≤ fuel by omega)
    rw [Nat.add_comm] at h
    subst fuel
    exact ⟨rfl,rfl⟩
  | succ n ih =>
    obtain _|k := depth
    · omega
    obtain ⟨f,h⟩ := Nat.exists_eq_add_of_le (show 5 ≤ fuel by omega)
    rw [Nat.add_comm] at h
    subst fuel
    have count : (2*(n+1)).toUInt64.toNat = 2*(n+1) := Nat.mod_eq_of_lt fits
    have more : (2*(n+1)).toUInt64 ≠ 0 := by
      intro h
      rw [h] at count
      change 0 = _ at count
      omega
    have prev : (2*(n+1)).toUInt64 - 2 = (2*n).toUInt64 := by
      have h : (2*n).toUInt64.toNat = 2*n := Nat.mod_eq_of_lt (by omega)
      apply UInt64.toNat_inj.mp
      rw [UInt64.toNat_sub_of_le _ _ (by rw [UInt64.le_iff_toNat_le,count]; change 2 ≤ _; omega),count,h]
      change _ - 2 = _
      omega
    simp only [tagSteps,openTags1,latestTag,«$block_Body::tag_record_1$fuel»,
      «$block_Body::tag_record_4$fuel»,«$block_Body::tag_record_5$fuel»,
      «$block_Body::tag_record_8$fuel»,«$block_Body::tag_record_9$fuel»,
      beq_eq_false_iff_ne.mpr more,Bool.false_eq_true,ite_false,prev,beq_iff_eq,wideId]
    by_cases matchId : at64 body.tag_records (2*n).toUInt64 = UInt64.ofInt (Int.ofNat id.toNat) <;>
      simp only [matchId,more,ite_true,ite_false,Id.run,pure]
    · exact ⟨trivial,rfl⟩
    · exact ih (by omega) k f (by omega) (by omega)

def recorded (body : Body) (id : UInt32) :=
  latestTag body.tag_records id (body.tag_records.size / 2)

theorem tag_latest (base : TagLoop) (body : Body) (id : UInt32)
    (paired : body.tag_records.size % 2 = 0) (fits : body.tag_records.size < 2^64) :
    Stable (fun n => tagAt base n body id)
      (fun n => «Body::tag_record$fuel» n body id) (recorded body id) := by
  let rows := body.tag_records.size / 2
  refine ⟨5*rows+5,?_⟩
  intro k hk
  obtain ⟨f,h⟩ := Nat.exists_eq_add_of_le (show 2 ≤ k by omega)
  rw [Nat.add_comm] at h
  subst k
  have count : body.tag_records.size = 2*rows := by unfold rows; omega
  have scan := tag_scan base body id rows (by omega) (f+2) f (by omega) (by omega)
  rw [← count] at scan
  exact scan

structure Access where
  resolver : Resolver
  tags : TagLoop

def readAt (s : Access) (n : Nat) := openReg (useAt s.resolver n) (tagAt s.tags n)

def carryTag (body : Body) (i : UInt64) (x : Value) :=
  let known := recorded body (at32 body.values i)
  if known ≠ 0 ∧ recorded body x.id = 0 then
    (body.tag_records.push (wideId x.id)).push known
  else body.tag_records

def withRead (body : Body) (i : UInt64) (x : Value) :=
  { body with
    values := body.values.setIfInBounds i.toNat x.id
    tag_records := carryTag body i x }

theorem read_local (s : Access) (body : Body) (b : SessionBuilder) (i : UInt64) (x : Value)
    (paired : body.tag_records.size % 2 = 0) (fits : body.tag_records.size < 2^64)
    (ok : LocalName b.raw (var_at body.registers i).id x.id) :
    Stable (fun n => readAt s n body b i)
      (fun n => «Body::read$fuel» n body b i)
      ((),withRead body i x,afterUse b) := by
  obtain ⟨u,used⟩ := use_local s.resolver b _ x ok
  obtain ⟨p,old⟩ := tag_latest s.tags body (at32 body.values i) paired fits
  obtain ⟨q,fresh⟩ := tag_latest s.tags body x.id paired fits
  refine ⟨max u (max p q)+1,?_⟩
  rintro (_|n) h
  · omega
  have a := (used (n+1) (by omega)).1
  have c := (old (n+1) (by omega)).1
  have e := (fresh (n+1) (by omega)).1
  have a' := (used n (by omega)).2
  have c' := (old n (by omega)).2
  have e' := (fresh n (by omega)).2
  simp only [readAt,openReg,«Body::read$fuel»,a,a',Option.bind_eq_bind,Option.bind_some,
    c,c',e,e',bne_iff_ne,beq_iff_eq,withRead,carryTag]
  by_cases known : recorded body (at32 body.values i) = 0 <;>
    by_cases tagged : recorded body x.id = 0 <;>
    simp only [known,tagged,ne_eq,ite_true,ite_false,pure,Option.bind_some,
      not_true_eq_false,not_false_eq_true,and_true,and_false,beq_iff_eq] <;>
    first | rfl | exact ⟨rfl,rfl⟩

theorem tags_finite (body : Body) (i : UInt64) (x : Value)
    (paired : body.tag_records.size % 2 = 0) :
    (withRead body i x).tag_records.size % 2 = 0 ∧
    (withRead body i x).tag_records.size ≤ body.tag_records.size + 2 := by
  simp only [withRead,carryTag]
  split
  · simp only [Array.size_push]; omega
  · omega

abbrev ReadResult := Unit × Body × SessionBuilder
abbrev RefreshAll := UInt64 → UInt64 → SessionBuilder → Body → ReadResult
abbrev RefreshList := UInt64 → UInt64 → SessionBuilder → U → Body → ReadResult

structure RefreshSeeds where
  access : Access
  regs : RefreshAll
  ops : RefreshList

def registerSteps (s : RefreshSeeds) : Nat → RefreshAll
  | 0 => s.regs
  | n+1 => openRefresh4 (registerSteps s n) (readAt s.access n)

def operandSteps (s : RefreshSeeds) : Nat → RefreshList
  | 0 => s.ops
  | n+1 => openRefresh8 (operandSteps s n) (readAt s.access n)

def walkAt (s : RefreshSeeds) (all : Bool) (ops : U) (body : Body) (b : SessionBuilder)
    (i stop : UInt64) (k : Nat) :=
  if all then registerSteps s k i stop b body else operandSteps s k i stop b ops body

noncomputable def walkFuel (all : Bool) (ops : U) (body : Body) (b : SessionBuilder)
    (i stop : UInt64) (k : Nat) : Option ReadResult :=
  if all then «$block_Body::read_operands_4$fuel» k i stop b body
  else «$block_Body::read_operands_8$fuel» k i stop b ops body

def sourceIndex (all : Bool) (ops : U) (i : UInt64) := if all then i else at64 ops i

def walk (src : UInt64 → UInt64) (val : UInt64 → Value) :
    Nat → UInt64 → Body → SessionBuilder → ReadResult
  | 0,_,body,b => ((),body,b)
  | n+1,i,body,b =>
    let j := src i
    walk src val n (i+1) (withRead body j (val j)) (afterUse b)

theorem walk_helpers (src : UInt64 → UInt64) (val : UInt64 → Value) (n : Nat) (i : UInt64)
    (body : Body) (b : SessionBuilder) : (walk src val n i body b).2.2.helpers = b.helpers := by
  induction n generalizing i body b with
  | zero => rfl
  | succ n ih =>
    rw [walk]
    exact ih _ _ _

theorem walk_step (s : RefreshSeeds) (all : Bool) (ops : U) (body : Body)
    (b : SessionBuilder) (i stop : UInt64) (more : i < stop) (out : Body)
    (next : SessionBuilder) (ans : ReadResult) (same : next.helpers = b.helpers)
    (read : Stable (fun n => readAt s.access n body b (sourceIndex all ops i))
      (fun n => «Body::read$fuel» n body b (sourceIndex all ops i)) ((),out,next))
    (tail : Stable (walkAt s all ops out next (i+1) stop)
      (walkFuel all ops out next (i+1) stop) ans) :
    Stable (walkAt s all ops body b i stop) (walkFuel all ops body b i stop) ans := by
  obtain ⟨q,head⟩ := read
  obtain ⟨p,rest⟩ := tail
  refine ⟨max p q + 3,?_⟩
  intro k hk
  obtain ⟨f,h⟩ := Nat.exists_eq_add_of_le (show 3 ≤ k by omega)
  rw [Nat.add_comm] at h
  subst k
  have a := (head (f+2) (by omega)).1
  have c := (head (f+1) (by omega)).2
  have a' := (rest (f+2) (by omega)).1
  have c' := (rest f (by omega)).2
  cases all <;>
    simp only [sourceIndex,walkAt,walkFuel,Bool.false_eq_true,ite_true,ite_false] at a c a' c' ⊢
  · rw [operandSteps]
    simp only [openRefresh8,decide_eq_true more,ite_true,a,commit_helpers b next same,
      «$block_Body::read_operands_8$fuel»,«$block_Body::read_operands_9$fuel»,
      «$block_Body::read_operands_11$fuel»,c,Option.bind_eq_bind,Option.bind_some]
    exact ⟨a',c'⟩
  · rw [registerSteps]
    simp only [openRefresh4,decide_eq_true more,ite_true,a,commit_helpers b next same,
      «$block_Body::read_operands_4$fuel»,«$block_Body::read_operands_5$fuel»,
      «$block_Body::read_operands_7$fuel»,c,Option.bind_eq_bind,Option.bind_some]
    exact ⟨a',c'⟩

theorem walk_exact (s : RefreshSeeds) (all : Bool) (ops : U) (body : Body)
    (b : SessionBuilder) (val : UInt64 → Value) (i stop : UInt64) (n : Nat)
    (count : i.toNat + n = stop.toNat)
    (paired : body.tag_records.size % 2 = 0)
    (fits : body.tag_records.size + 2*n < 2^64)
    (live : ∀ k, i ≤ k → k < stop → let j := sourceIndex all ops k
      LocalName b.raw (var_at body.registers j).id (val j).id) :
    Stable (walkAt s all ops body b i stop) (walkFuel all ops body b i stop)
      (walk (sourceIndex all ops) val n i body b) := by
  induction n generalizing i body b with
  | zero =>
    refine ⟨3,?_⟩
    intro k hk
    obtain ⟨f,h⟩ := Nat.exists_eq_add_of_le hk
    rw [Nat.add_comm] at h
    subst k
    have done : ¬i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    cases all
    · simp only [walkAt,walkFuel,Bool.false_eq_true,ite_false]
      rw [operandSteps]
      simp only [openRefresh8,Bool.false_eq_true,ite_false,
        «$block_Body::read_operands_8$fuel»,decide_eq_false done]
      exact ⟨rfl,rfl⟩
    · simp only [walkAt,walkFuel,ite_true]
      rw [registerSteps]
      simp only [openRefresh4,Bool.false_eq_true,ite_false,
        «$block_Body::read_operands_4$fuel»,decide_eq_false done]
      exact ⟨rfl,rfl⟩
  | succ n ih =>
    have more : i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    have inc : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := stop.toNat_lt; omega)]
    let j := sourceIndex all ops i
    have head := read_local s.access body b j (val j) paired (by omega) (live i (UInt64.le_iff_toNat_le.mpr (Nat.le_refl _)) more)
    obtain ⟨even,bound⟩ := tags_finite body j (val j) paired
    refine walk_step s all ops body b i stop more _ (afterUse b) _ rfl head (ih _ _ (i+1) (by omega) even (by omega) ?_)
    intro k lo hi
    apply still_local b
    exact live k (by rw [UInt64.le_iff_toNat_le] at lo ⊢; omega) hi

def refreshAt (s : RefreshSeeds) (k : Nat) :=
  openRefresh (registerSteps s k) (operandSteps s k)

def visitCount (body : Body) (ops : U) :=
  if body.refresh_all then body.registers.size else ops.size

def refreshed (body : Body) (b : SessionBuilder) (ops : U) (val : UInt64 → Value) :=
  walk (sourceIndex body.refresh_all ops) val (visitCount body ops) 0 body b

theorem refresh_exact (s : RefreshSeeds) (ops : U) (body : Body)
    (b : SessionBuilder) (val : UInt64 → Value)
    (paired : body.tag_records.size % 2 = 0)
    (fits : body.tag_records.size + 2 * visitCount body ops < 2^64)
    (live : ∀ k : UInt64, k.toNat < visitCount body ops →
      let j := sourceIndex body.refresh_all ops k
      LocalName b.raw (var_at body.registers j).id (val j).id) :
    Stable (fun k => refreshAt s k body b ops)
      (fun k => «Body::read_operands$fuel» k body b ops) (refreshed body b ops val) := by
  have len : (visitCount body ops).toUInt64.toNat = visitCount body ops :=
    Nat.mod_eq_of_lt (by omega)
  have trace := walk_exact s body.refresh_all ops body b val 0 (visitCount body ops).toUInt64
    (visitCount body ops) (by rw [len,UInt64.toNat_zero,Nat.zero_add]) paired fits
    (fun k _ hi => live k (by rw [UInt64.lt_iff_toNat_lt,len] at hi; exact hi))
  obtain ⟨q,run⟩ := trace
  refine ⟨q+3,?_⟩
  intro k hk
  obtain ⟨f,h⟩ := Nat.exists_eq_add_of_le (show 3 ≤ k by omega)
  rw [Nat.add_comm] at h
  subst k
  have a := (run (f+3) (by omega)).1
  have c := (run f (by omega)).2
  cases mode : body.refresh_all <;>
    simp only [walkAt,walkFuel,refreshed,visitCount,mode,Bool.false_eq_true,ite_true,ite_false,
      refreshAt,openRefresh,«Body::read_operands$fuel»,«$block_Body::read_operands_0$fuel»] at a c ⊢ <;>
    exact ⟨a,c⟩

-- Refresh preserves the size of the value table and does not disturb
-- receivers. Repeated indices denote the same live SSA value.
theorem walk_table (src : UInt64 → UInt64) (val : UInt64 → Value)
    (n : Nat) (i : UInt64) (body : Body) (b : SessionBuilder) :
    let out := (walk src val n i body b).2.1
    out.values.size = body.values.size ∧ out.entry_reads = body.entry_reads := by
  induction n generalizing i body b with
  | zero => exact ⟨rfl,rfl⟩
  | succ n ih =>
    obtain ⟨size,same⟩ := ih (i+1) (withRead body (src i) (val (src i))) (afterUse b)
    exact ⟨size.trans Array.size_setIfInBounds,same⟩

theorem walk_value (src : UInt64 → UInt64) (val : UInt64 → Value)
    (n : Nat) (i : UInt64) (body : Body) (b : SessionBuilder) (j : UInt64)
    (fits : i.toNat + n < 2^64) (valid : j.toNat < body.values.size)
    (found : body.values[j.toNat]? = some (val j).id ∨
      ∃ k : UInt64, i.toNat ≤ k.toNat ∧ k.toNat < i.toNat+n ∧ src k = j) :
    (walk src val n i body b).2.1.values[j.toNat]? = some (val j).id := by
  induction n generalizing i body b with
  | zero =>
    rcases found with h|⟨k,_,_,_⟩
    · exact h
    · omega
  | succ n ih =>
    have inc : (i+1).toNat = i.toNat+1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by omega)]
    refine ih (i+1) (withRead body (src i) (val (src i))) (afterUse b) (by omega) ?_ ?_
    · simpa only [withRead,Array.size_setIfInBounds] using valid
    simp only [withRead,Array.getElem?_setIfInBounds,UInt64.toNat_inj]
    by_cases same : src i = j
    · left
      simp [same,valid]
    · rcases found with h|⟨k,lo,hi,key⟩
      · left
        simp [h,same]
      · have different : i.toNat ≠ k.toNat :=
          fun eq => same ((congrArg src (UInt64.toNat_inj.mp eq)).trans key)
        exact Or.inr ⟨k,by omega,by omega,key⟩

theorem refreshed_value (body : Body) (b : SessionBuilder) (x y : UInt64) (val : UInt64 → Value)
    (j : UInt64) (operand : j = x ∨ j = y) (valid : j.toNat < body.values.size)
    (registered : j.toNat < body.registers.size) (fits : body.registers.size < 2^64) :
    (refreshed body b #[x,y] val).2.1.values[j.toNat]? = some (val j).id := by
  apply walk_value
  · simp only [visitCount,UInt64.toNat_zero,Nat.zero_add]
    split
    · exact fits
    · change 2 < 2^64; decide
  · exact valid
  · right
    cases mode : body.refresh_all
    · rcases operand with rfl|rfl
      · exact ⟨0,Nat.le_refl _,by simp [visitCount,mode],rfl⟩
      · exact ⟨1,by decide,by simp [visitCount,mode],rfl⟩
    · exact ⟨j,Nat.zero_le _,by simpa [visitCount,mode] using registered,rfl⟩

abbrev ReceiverLoop := UInt64 → UInt64 → U → Body → Unit × Body

def recvSteps (base : ReceiverLoop) : Nat → ReceiverLoop
  | 0 => base
  | n+1 => openRecv1 (recvSteps base n)

def receiveOne (body : Body) (i : UInt64) :=
  let v := «Body::entry_read» body i
  if is_invalid v then body
  else {body with values := body.values.setIfInBounds i.toNat v.id}

def receivers (ops : U) : Nat → UInt64 → Body → Body
  | 0,_,body => body
  | n+1,i,body => receivers ops n (i+1) (receiveOne body (at64 ops i))

theorem receiver_loop (base : ReceiverLoop) (ops : U) (n : Nat) (i stop : UInt64)
    (span : i.toNat + n = stop.toNat) (body : Body) (depth fuel : Nat)
    (enough : n+1 ≤ depth) (time : 5*n+2 ≤ fuel) :
    recvSteps base depth i stop ops body = ((),receivers ops n i body) ∧
    «$block_Body::operand_receivers_1$fuel» fuel i stop ops body =
      some ((),receivers ops n i body) := by
  induction n generalizing i body depth fuel with
  | zero =>
    obtain _|k := depth
    · omega
    obtain ⟨f,h⟩ := Nat.exists_eq_add_of_le (show 2 ≤ fuel by omega)
    rw [Nat.add_comm] at h
    subst fuel
    have done : ¬ i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    simp only [recvSteps,openRecv1,«$block_Body::operand_receivers_1$fuel»,
      decide_eq_false done,Bool.false_eq_true,ite_false]
    exact ⟨rfl,rfl⟩
  | succ n ih =>
    obtain _|k := depth
    · omega
    obtain ⟨f,h⟩ := Nat.exists_eq_add_of_le (show 5 ≤ fuel by omega)
    rw [Nat.add_comm] at h
    subst fuel
    have more : i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    have inc : (i+1).toNat = i.toNat + 1 := by
      rw [UInt64.toNat_add,UInt64.toNat_one,Nat.mod_eq_of_lt (by have := stop.toNat_lt; omega)]
    have tail := ih (i+1) (by omega) (receiveOne body (at64 ops i)) k f (by omega) (by omega)
    cases hit : is_invalid («Body::entry_read» body (at64 ops i)) <;>
      simp only [recvSteps,openRecv1,receivers,receiveOne,
        «$block_Body::operand_receivers_1$fuel»,«$block_Body::operand_receivers_2$fuel»,
        «$block_Body::operand_receivers_4$fuel»,«$block_Body::operand_receivers_5$fuel»,
        «$block_Body::operand_receivers_6$fuel»,«$block_Body::operand_receivers_7$fuel»,
        decide_eq_true more,hit,Bool.not_true,Bool.not_false,Bool.false_eq_true,
        ite_true,ite_false] at tail ⊢ <;> exact tail

theorem receiver_exact (base : ReceiverLoop) (body : Body) (ops : U) (fits : ops.size < 2^64) :
    Stable (fun k => openRecv (recvSteps base k) body ops)
      (fun k => «Body::operand_receivers$fuel» k body ops)
      ((),receivers ops ops.size 0 body) := by
  refine ⟨5*ops.size+4,?_⟩
  intro k hk
  obtain ⟨f,h⟩ := Nat.exists_eq_add_of_le (show 2 ≤ k by omega)
  rw [Nat.add_comm] at h
  subst k
  have count : ops.size.toUInt64.toNat = ops.size := Nat.mod_eq_of_lt fits
  exact receiver_loop base ops ops.size 0 ops.size.toUInt64
    (by rw [UInt64.toNat_zero,Nat.zero_add,count]) body (f+2) f (by omega) (by omega)

def replaceEntry (body : Body) (j : UInt64) (fallback : Value) :=
  let v := «Body::entry_read» body j
  if is_invalid v then fallback else v

theorem entry_exact (body : Body) (j : UInt64) :
    «Body::entry_read» body j = ⟨body.entry_reads[j.toNat]?.getD invalid⟩ := by
  simp only [«Body::entry_read»,«$block_Body::entry_read_0»]
  cases body.entry_reads[j.toNat]? <;> rfl

theorem override_step (body : Body) (i j : UInt64) (x : Value)
    (valid : j.toNat < body.values.size) (old : body.values[j.toNat]? = some x.id) :
    (receiveOne body i).values[j.toNat]? =
      some (if i = j then (replaceEntry body j x).id else x.id) := by
  by_cases same : i = j
  · subst i
    cases h : is_invalid («Body::entry_read» body j)
    · simp [receiveOne,replaceEntry,h,valid]
    · simpa only [receiveOne,replaceEntry,h,ite_true] using old
  · simp only [receiveOne,ite_eq_right same]
    split
    · exact old
    · simp [UInt64.toNat_inj,same,old]

theorem override_pair (body : Body) (x y : UInt64) (v : Value) (j : UInt64)
    (member : j = x ∨ j = y) (valid : j.toNat < body.values.size)
    (old : body.values[j.toNat]? = some v.id) :
    «Body::value» (receivers #[x,y] 2 0 body) j = replaceEntry body j v := by
  have first := override_step body x j v valid old
  let w := if x = j then replaceEntry body j v else v
  have eq : (receiveOne body x).values[j.toNat]? = some w.id := by
    rw [first]
    unfold w
    split <;> rfl
  have size : (receiveOne body x).values.size = body.values.size := by
    simp only [receiveOne]
    split
    · rfl
    · exact Array.size_setIfInBounds
  have second := override_step (receiveOne body x) y j w (by rw [size]; exact valid) eq
  have keep : «Body::entry_read» (receiveOne body x) j = «Body::entry_read» body j := by
    simp only [receiveOne]
    split <;> rfl
  change Value.mk (at32 (receiveOne (receiveOne body x) y).values j) = _
  rw [(Transfer.access _ #[] j).1,second]
  simp only [w,replaceEntry,keep,Option.getD_some]
  by_cases same : y = j
  · simp only [same,ite_true]
    split <;> simp_all
  · have left : x = j := (member.resolve_right (Ne.symm same)).symm
    simp [same,left]

def finalBody (body : Body) (b : SessionBuilder) (x y : UInt64) (val : UInt64 → Value) :=
  receivers #[x,y] 2 0 (refreshed body b #[x,y] val).2.1

theorem refreshed_operand (body : Body) (b : SessionBuilder) (x y : UInt64)
    (val : UInt64 → Value) (j : UInt64) (member : j = x ∨ j = y)
    (valid : j.toNat < body.values.size) (registered : j.toNat < body.registers.size)
    (fits : body.registers.size < 2^64) :
    «Body::value» (finalBody body b x y val) j = replaceEntry body j (val j) := by
  have lookup := refreshed_value body b x y val j member valid registered fits
  have ⟨size,entries⟩ := walk_table (sourceIndex body.refresh_all #[x,y]) val
    (visitCount body #[x,y]) 0 body b
  unfold finalBody
  rw [override_pair _ _ _ (val j) _ member (by rw [← size] at valid; exact valid) lookup]
  simp only [replaceEntry,entry_exact,refreshed,entries]

structure Transport where
  writer : WriteLoop
  reader : DecodeLoop
  index : RecordLoop
  copy : CopyLoop
  refresh : RefreshSeeds
  receiver : ReceiverLoop

structure Request where
  header : Header
  inst : InstRow
  body : Body
  builder : SessionBuilder

def rowSymbol (i : Index) (a : Request) := n32 («Program::op» i.program a.inst.a)

def operandPlace (p : Place) (x y : UInt64) :=
  {p with words := p.words ++ #[2,x,y]}

-- The source row at the indexed instruction has already passed the
-- planner's non-word exclusions. The operands and symbol below come
-- from its Program, not from independently chosen tables.
structure RowInputs (i : Index) (p : Place) (a : Request) (key : UInt32)
    (x y : UInt64) : Prop where
  row : i.program.insts[(targetInst i p).toNat]? = some a.inst
  symbol : rowSymbol i a = key
  index : a.header.index.size < 2^64
  left : operandIndex a.header i.program (a.inst.a+1) = x
  right : operandIndex a.header i.program (a.inst.a+2) = y
  first : x ≠ absentOffset
  second : y ≠ absentOffset
  space : p.words.size+6 < 2^64

theorem pair_at_row (i : Index) (p : Place) (a : Request) (key : UInt32)
    (x y : UInt64) (ok : RowInputs i p a key x y) :
    (i.program.insts[(targetInst i p).toNat]?).map (fun row =>
      (n32 («Program::op» i.program row.a),«Header::binary_operands» a.header i.program row #[])) =
      some (key,true,#[x,y]) := by
  rw [ok.row]
  simp only [Option.map_some,operand_pair _ _ _ _ ok.index,ok.left,ok.right,
    ite_eq_right ok.first,show (y != absentOffset) = true from bne_iff_ne.mpr ok.second]
  rw [← ok.symbol]
  rfl

def streamAt (s : Transport) (i : Index) (p : Place) (a : Request) (k : Nat) :=
  let key := rowSymbol i a
  let pos := locate s.index (mapAt i p key) i.start i.stop (targetInst i p) k
  let ops := («Header::binary_operands» a.header i.program a.inst #[]).2
  let encoded := openWriteOps (writeSteps s.writer k) ops p.words
  let data := copyAt s.copy k (rowsAt p key) pos.2 encoded.2
  openReadOps (decodeSteps s.reader k) ⟨data.2 ++ p.after,p.words.size.toUInt64⟩ #[]

noncomputable def streamFuel (i : Index) (p : Place) (a : Request) (k : Nat) :
    Option (UInt64 × Words × U) := do
  let key := rowSymbol i a
  let pos ← locationFuel (mapAt i p key) i.start i.stop (targetInst i p) k
  let ops := («Header::binary_operands» a.header i.program a.inst #[]).2
  let encoded ← «append_operands$fuel» k ops p.words
  let data ← «append_planned$fuel» k (rowsAt p key) pos.2 encoded.2
  «operand_words$fuel» k ⟨data.2 ++ p.after,p.words.size.toUInt64⟩ #[]

theorem stream_exact (s : Transport) (i : Index) (p : Place) (a : Request)
    (key : UInt32) (x y code arg : UInt64) (ok : RowInputs i p a key x y)
    (selected : «Ops::word_request» p.ops key true = some (code,arg))
    (pos : Positioned i p key)
    (move : Transferred s.copy p.ops p.plan p.later (operandPlace p x y).words p.fi p.bi p.ii
      key code arg) :
    Stable (streamAt s i p a) (streamFuel i p a)
      (2,packet (operandPlace p x y).words p.after code arg wordKind,#[x,y]) := by
  have entry := pair_at_row i p a key x y ok
  rw [ok.row] at entry
  have ops : «Header::binary_operands» a.header i.program a.inst #[] = (true,#[x,y]) :=
    congrArg Prod.snd (Option.some.inj entry)
  obtain ⟨q,loc⟩ := selected_index s.index i p key code arg selected pos
  obtain ⟨t,write⟩ := operand_write s.writer p.words x y
  obtain ⟨u,copy⟩ := move
  let later := #[code,arg,wordKind] ++ p.after
  have room : p.words.size+3 < 2^64 := by have := ok.space; omega
  have read := operand_decode s.reader #[] _ _ _ (header_exact p.words later 2 x y room)
  rw [cursor_after _ _ _ _ _ room] at read
  have eq : (p.words.size+3).toUInt64 = (operandPlace p x y).words.size.toUInt64 := by
    simp [operandPlace]
  unfold packet later at read
  rw [← Array.append_assoc,eq] at read
  obtain ⟨v,decode⟩ := read
  refine ⟨max q (max t (max u v)),?_⟩
  intro k hk
  obtain ⟨ha,hb⟩ := loc k (by omega)
  obtain ⟨hc,hd⟩ := write k (by omega)
  obtain ⟨he,hf⟩ := copy k (by omega)
  unfold streamAt streamFuel
  simp only [ok.symbol,ha,hb,ops,hc,hd,Option.bind_eq_bind,Option.bind_some]
  unfold rowsAt
  dsimp only [operandPlace] at he hf
  rw [he,hf]
  exact decode k (by omega)

def actualValue (a : Request) (val : UInt64 → Value) (j : UInt64) :=
  replaceEntry a.body j (val j)

def afterRefresh (a : Request) (val : UInt64 → Value) (x y : UInt64) :=
  (refreshed a.body a.builder #[x,y] val).2.2

structure LiveInputs (a : Request) (val : UInt64 → Value) (x y : UInt64) : Prop where
  paired : a.body.tag_records.size % 2 = 0
  capacity : a.body.tag_records.size + 2 * visitCount a.body #[x,y] < 2^64
  declared : a.body.registers.size < 2^64
  covered : ∀ j, j = x ∨ j = y → j.toNat < a.body.values.size ∧ j.toNat < a.body.registers.size
  live : ∀ k : UInt64, k.toNat < visitCount a.body #[x,y] →
    let j := sourceIndex a.body.refresh_all #[x,y] k
    LocalName a.builder.raw (var_at a.body.registers j).id (val j).id

-- Unfold the class of planned binary instructions for which Body.inst
-- does the normal read before applying entry receivers. The caller
-- establishes phase exclusions and the absence of a source-location
-- change between these reads and the packet.
def stagedAt (s : Transport) (i : Index) (p : Place) (a : Request)
    (gen : Seeds) (k : Nat) :=
  let data := streamAt s i p a k
  let ops := data.2.2
  let update := refreshAt s.refresh k a.body a.builder ops
  let body := (openRecv (recvSteps s.receiver k) update.2.1 ops).2
  packetAt gen k update.2.2 data.2.1 body.optimize
    («Body::value» body (at64 ops 0)) («Body::value» body (at64 ops 1))

noncomputable def stagedFuel (i : Index) (p : Place) (a : Request) (k : Nat) :
    Option (Value × SessionBuilder × Words) := do
  let data ← streamFuel i p a k
  let ops := data.2.2
  let update ← «Body::read_operands$fuel» k a.body a.builder ops
  let received ← «Body::operand_receivers$fuel» k update.2.1 ops
  «planned_packet$fuel» k update.2.2 data.2.1 received.2.optimize
    («Body::value» received.2 (at64 ops 0)) («Body::value» received.2 (at64 ops 1))

def readMode (a : Request) (val : UInt64 → Value) (x y : UInt64) :=
  (finalBody a.body a.builder x y val).optimize

theorem staged_dispatch (s : Transport) (i : Index) (p : Place) (a : Request)
    (gen : Seeds) (val : UInt64 → Value) (key : UInt32) (x y code arg : UInt64)
    (ok : RowInputs i p a key x y) (localNames : LiveInputs a val x y)
    (selected : «Ops::word_request» p.ops key true = some (code,arg))
    (pos : Positioned i p key)
    (move : Transferred s.copy p.ops p.plan p.later (operandPlace p x y).words p.fi p.bi p.ii
      key code arg)
    (out : Value × SessionBuilder × Words)
    (packetRun :
      let b := afterRefresh a val x y
      let words := packet (operandPlace p x y).words p.after code arg wordKind
      let opt := readMode a val x y
      Stable (fun n => packetAt gen n b words opt (actualValue a val x) (actualValue a val y))
        (fun n => «planned_packet$fuel» n b words opt (actualValue a val x) (actualValue a val y)) out) :
    Stable (stagedAt s i p a gen) (stagedFuel i p a) out := by
  obtain ⟨q,wire⟩ := stream_exact s i p a key x y code arg ok selected pos move
  obtain ⟨r,read⟩ := refresh_exact s.refresh #[x,y] a.body a.builder val localNames.paired
    localNames.capacity localNames.live
  obtain ⟨t,applyReceivers⟩ := receiver_exact s.receiver
    (refreshed a.body a.builder #[x,y] val).2.1 #[x,y] (by change 2 < 2^64; decide)
  obtain ⟨u,finish⟩ := packetRun
  have get (j : UInt64) (member : j = x ∨ j = y) :
      «Body::value» (finalBody a.body a.builder x y val) j = actualValue a val j := by
    obtain ⟨valid,registered⟩ := localNames.covered j member
    exact refreshed_operand a.body a.builder x y val j member valid registered localNames.declared
  have lhs := get x (Or.inl rfl)
  have rhs := get y (Or.inr rfl)
  unfold finalBody at lhs rhs
  refine ⟨max q (max r (max t u)),?_⟩
  intro k hk
  obtain ⟨aa,ab⟩ := wire k (by omega)
  obtain ⟨ba,bb⟩ := read k (by omega)
  obtain ⟨ca,cb⟩ := applyReceivers k (by omega)
  change openRecv _ _ _ = ((),receivers #[x,y] 2 0 _) at ca
  change _ = some ((),receivers #[x,y] 2 0 _) at cb
  simp only [stagedAt,stagedFuel,aa,ab,Option.bind_eq_bind,Option.bind_some,ba,bb,ca,cb,
    show at64 #[x,y] 0 = x from rfl,show at64 #[x,y] 1 = y from rfl,lhs,rhs]
  exact finish k (by omega)

theorem staged_word (t : Transport) (i : Index) (p : Place) (a : Request) (s : Seeds)
    (val : UInt64 → Value) (j k : UInt64) (wrapping : Bool) (op : WordOp)
    (symbols : Unshadowed p.ops wrapping op)
    (ok : RowInputs i p a (spelling p.ops wrapping op) j k)
    (pos : Positioned i p (spelling p.ops wrapping op)) (live : LiveInputs a val j k)
    (env : UInt32 → UInt64) (l r : UInt64) :
    let b := afterRefresh a val j k
    let x := actualValue a val j
    let y := actualValue a val k
    Space b → Available (state b env) 1 →
    SSAWord (state b env) x.id l → SSAWord (state b env) y.id r →
    ∃ out, Stable (stagedAt t i p a s) (stagedFuel i p a)
      (out.1,out.2,past (operandPlace p j k) binaryPlan.toUInt64 (request op)) ∧
      is_invalid out.1 = false ∧ out.2.helpers = b.helpers ∧
      out.2.raw.position = b.raw.position ∧ observeWord env (unpack out) = WordOp.value l r op := by
  intro b x y free room left right
  have selected := producer_word p.ops wrapping op symbols
  have moved := transfer_word t.copy p.ops wrapping op symbols p.plan p.later (operandPlace p j k).words
    p.fi p.bi p.ii pos.fits
  have space : (operandPlace p j k).words.size+3 < 2^64 := by
    simp only [operandPlace,Array.size_append]
    change p.words.size+3+3 < 2^64
    exact ok.space
  obtain ⟨out,run,evidence⟩ :=
    packet_word s b free env room op x y l r left right (readMode a val j k)
      (operandPlace p j k).words p.after space
  exact ⟨out,
    staged_dispatch t i p a s val _ _ _ _ _ ok live selected pos moved _ run,evidence⟩

theorem staged_guard (t : Transport) (i : Index) (p : Place) (a : Request) (s : Seeds)
    (val : UInt64 → Value) (j k : UInt64) (op : GuardOp)
    (symbols : GuardSymbol p.ops op)
    (ok : RowInputs i p a (guardKey p.ops op) j k)
    (pos : Positioned i p (guardKey p.ops op)) (live : LiveInputs a val j k)
    (env : UInt32 → UInt64) (l r : UInt64) :
    let b := afterRefresh a val j k
    let x := actualValue a val j
    let y := actualValue a val k
    Space b → Available (state b env) 2 →
    SSAWord (state b env) x.id l → SSAWord (state b env) y.id r →
    ∃ last cmp ext, Inputs s b last x y (readMode a val j k) ∧
      Generated last.raw (compareData last.raw op.code x.id) #[x.id,y.id]
        (truthy («Builder::ty_of» last.raw x.id)) cmp ∧
      Generated cmp.2 (row convertCat extendUnsigned scalar64) #[cmp.1] scalar64 ext ∧
      Stable (stagedAt t i p a s) (stagedFuel i p a)
        ((combine last ext).1,(combine last ext).2,past (operandPlace p j k) comparePlan.toUInt64 op.tag) ∧
      is_invalid (combine last ext).1 = false ∧
      last.helpers = b.helpers ∧ ext.2.position = b.raw.position ∧
      readComparison env cmp (combine last ext) = some (asWord (GuardOp.test l r op)) := by
  intro b x y free room left right
  have selected := producer_guard p.ops op symbols
  have moved := transfer_guard t.copy p.ops op symbols p.plan p.later (operandPlace p j k).words
    p.fi p.bi p.ii pos.fits
  have space : (operandPlace p j k).words.size+3 < 2^64 := by
    simp only [operandPlace,Array.size_append]
    change p.words.size+3+3 < 2^64
    exact ok.space
  obtain ⟨last,cmp,ext,inputs,generated,wide,run,evidence⟩ :=
    packet_guard s b free env room op x y l r left right (readMode a val j k)
      (operandPlace p j k).words p.after space
  exact ⟨last,cmp,ext,inputs,generated,wide,
    staged_dispatch t i p a s val _ _ _ _ _ ok live selected pos moved _ run,evidence⟩

end Resumption.Vesper.Scalar
