namespace Resumption.Vesper.Scalar
open ResumeEquations Transfer

-- These are symbol conditions on the actual operator table. Under
-- collisions an earlier arm wins. Only the entries tested before the
-- requested operator need to differ.
def prior (o : Ops) : WordOp → _root_.List UInt32
  | .plus => []
  | .minus => [o.plus,o.wrapping_add]
  | .remainder => [o.plus,o.wrapping_add,o.minus,o.wrapping_sub,o.star,o.wrapping_mul,o.slash]

def spelling (o : Ops) (wrapping : Bool) : WordOp → UInt32
  | .plus => if wrapping then o.wrapping_add else o.plus
  | .minus => if wrapping then o.wrapping_sub else o.minus
  | .remainder => o.percent

def comparisons (o : Ops) := [o.eq,o.ne,o.lt,o.le,o.gt,o.ge]

def Unshadowed (o : Ops) (wrapping : Bool) (op : WordOp) : Prop :=
  spelling o wrapping op ∉ comparisons o ++ prior o op

theorem producer_word (o : Ops) (wrapping : Bool) (op : WordOp)
    (symbols : Unshadowed o wrapping op) :
    «Ops::word_request» o (spelling o wrapping op) true = some (binaryPlan.toUInt64,request op) := by
  cases op <;> cases wrapping <;>
    simp [Unshadowed,spelling,prior,comparisons] at symbols <;>
    simp [«Ops::word_request»,«Ops::is_comparison»,spelling,request,binaryPlan,symbols]

def guardKey (o : Ops) : GuardOp → UInt32
  | .equal => o.eq
  | .within => o.le

def GuardSymbol (o : Ops) : GuardOp → Prop
  | .equal => True
  | .within => o.le ∉ [o.eq,o.ne,o.lt]

theorem producer_guard (o : Ops) (op : GuardOp) (symbols : GuardSymbol o op) :
    «Ops::word_request» o (guardKey o op) true = some (comparePlan.toUInt64,op.tag) := by
  cases op <;> simp [GuardSymbol] at symbols <;>
    simp [«Ops::word_request»,«Ops::is_comparison»,«Ops::plan_cc»,add,guardKey,GuardOp.tag,comparePlan,symbols]

-- Coordinates and payload are ordered exactly as in the plan table.
-- Both the old prefix and the packed coercion word are unrestricted.
def site (plan : U) (fi bi ii : UInt64) := ((plan.push fi).push bi).push ii

theorem append_exact (plan : U) (fi bi ii code arg pack : UInt64) :
    append_record plan fi bi ii code arg pack =
      ((),site plan fi bi ii ++ #[code,arg,pack]) := by
  change ((),(((site plan fi bi ii).push code).push arg).push pack) = _
  simp only [Array.push_eq_append,Array.append_assoc]
  rfl

theorem write_exact (o : Ops) (plan : U) (fi bi ii : UInt64)
    (key : UInt32) (unsigned : Bool) (pack : UInt64) :
    «Ops::plan_word» o plan fi bi ii key unsigned pack =
      ((),match «Ops::word_request» o key unsigned with
        | some (code,arg) => site plan fi bi ii ++ #[code,arg,pack]
        | none => plan) := by
  cases h : «Ops::word_request» o key unsigned with
  | none =>
    simp only [«Ops::plan_word»,«$block_Ops::plan_word_0»,h]
    rfl
  | some pair =>
    rcases pair with ⟨code,arg⟩
    simp [«Ops::plan_word»,h,append_exact]

theorem write_word (o : Ops) (wrapping : Bool) (op : WordOp)
    (symbols : Unshadowed o wrapping op) (plan : U) (fi bi ii pack : UInt64) :
    «Ops::plan_word» o plan fi bi ii (spelling o wrapping op) true pack =
      ((),site plan fi bi ii ++ #[binaryPlan.toUInt64,request op,pack]) := by
  rw [write_exact,producer_word o wrapping op symbols]

theorem write_guard (o : Ops) (op : GuardOp) (symbols : GuardSymbol o op)
    (plan : U) (fi bi ii pack : UInt64) :
    «Ops::plan_word» o plan fi bi ii (guardKey o op) true pack =
      ((),site plan fi bi ii ++ #[comparePlan.toUInt64,op.tag,pack]) := by
  rw [write_exact,producer_guard o op symbols]

theorem unknown_symbol (o : Ops) (key : UInt32)
    (fresh : key ∉ comparisons o ++ prior o .remainder ++ [o.percent])
    (plan : U) (fi bi ii pack : UInt64) (unsigned : Bool) :
    «Ops::plan_word» o plan fi bi ii key unsigned pack = ((),plan) := by
  rw [write_exact]
  simp [prior,comparisons] at fresh
  simp [«Ops::word_request»,«Ops::is_comparison»,fresh]

theorem signed_difference (o : Ops) (symbols : GuardSymbol o .within)
    (plan : U) (fi bi ii pack : UInt64) :
    «Ops::plan_word» o plan fi bi ii o.le false pack ≠
      «Ops::plan_word» o plan fi bi ii o.le true pack := by
  simp [GuardSymbol] at symbols
  simp [write_exact,«Ops::word_request»,«Ops::is_comparison»,«Ops::plan_cc»,add,symbols]
  intro collision
  have disagree := congrArg Array.toList collision
  simp at disagree


abbrev CopyLoop := UInt64 → UInt64 → U → UInt64 → U → Unit × U

def copyLoop (base : CopyLoop) : Nat → CopyLoop
  | 0 => base
  | n+1 => openCopy1 (copyLoop base n)

def copyAt (base : CopyLoop) (n : Nat) := openCopy (copyLoop base n)

def payload (plan : U) (offset : UInt64) (words : U) :=
  let get := fun i => u64_at plan (add offset i)
  ((words.push (get 3)).push (get 4)).push (get 5)

-- Three payload words, even for a missing or truncated entry. The
-- executable needs four visits to the loop header. The fuel companion
-- also charges the entry, setup, body, increment and return blocks.
theorem copy_exact (base : CopyLoop) (n : Nat) (plan : U) (offset : UInt64) (words : U) :
    copyAt base (n+4) plan offset words = ((),payload plan offset words) ∧
    «append_planned$fuel» (n+13) plan offset words = some ((),payload plan offset words) := by
  constructor <;> rfl

theorem copy_stable (base : CopyLoop) (plan : U) (offset : UInt64) (words : U) :
    Stable (fun n => copyAt base n plan offset words)
      (fun n => «append_planned$fuel» n plan offset words) ((),payload plan offset words) := by
  refine ⟨13,?_⟩
  intro n hn
  have exec := (copy_exact base (n-4) plan offset words).1
  have fuel := (copy_exact base (n-13) plan offset words).2
  rw [Nat.sub_add_cancel (by omega : 4 ≤ n)] at exec
  rw [Nat.sub_add_cancel hn] at fuel
  exact ⟨exec,fuel⟩

theorem copy_record (base : CopyLoop) (plan later words : U) (fi bi ii code arg pack : UInt64)
    (fits : plan.size+6 < 2^64) :
    let rows := site plan fi bi ii ++ #[code,arg,pack] ++ later
    Stable (fun n => copyAt base n rows plan.size.toUInt64 words)
      (fun n => «append_planned$fuel» n rows plan.size.toUInt64 words)
      ((),words ++ #[code,arg,pack]) := by
  intro rows
  have sz : (site plan fi bi ii).size = plan.size+3 := by simp [site]
  have pos : plan.size.toUInt64.toNat = plan.size := Nat.mod_eq_of_lt (by omega)
  have get (i : Nat) (small : i < 3) :
      u64_at rows (add plan.size.toUInt64 (3+i.toUInt64)) = u64_at #[code,arg,pack] i.toUInt64 := by
    have ix : i.toUInt64.toNat = i := Nat.mod_eq_of_lt (by omega)
    have index : (add plan.size.toUInt64 (3+i.toUInt64)).toNat = plan.size+3+i := by
      change (plan.size.toUInt64 + (3+i.toUInt64)).toNat = _
      rw [UInt64.toNat_add,pos,UInt64.toNat_add,ix,show (3:UInt64).toNat = 3 from rfl]
      omega
    have item : rows[plan.size+3+i]? = #[code,arg,pack][i]? := by
      dsimp only [rows]
      rw [Array.getElem?_append_left (by simp [sz]; omega),Array.getElem?_append_right (by omega)]
      simp [sz]
    simp only [u64_at,«$block_u64_at_0»,index,ix,item]
  have exactWords : payload rows plan.size.toUInt64 words = words ++ #[code,arg,pack] := by
    have first : u64_at rows (add plan.size.toUInt64 3) = code := get 0 (by decide)
    have second : u64_at rows (add plan.size.toUInt64 4) = arg := get 1 (by decide)
    have third : u64_at rows (add plan.size.toUInt64 5) = pack := get 2 (by decide)
    simp only [payload,first,second,third,Array.push_eq_append,Array.append_assoc]
    rfl
  exact exactWords ▸ copy_stable base rows plan.size.toUInt64 words

-- The selector runs on a checked I64 operator. The site dispatcher
-- must supply the index of this record; the theorem allows any number
-- of subsequent records and any instruction-stream prefix.
def Transferred (base : CopyLoop) (o : Ops) (plan later words : U) (fi bi ii : UInt64)
    (key : UInt32) (code arg : UInt64) :=
  let rows := («Ops::plan_word» o plan fi bi ii key true wordKind).2 ++ later
  Stable (fun n => copyAt base n rows plan.size.toUInt64 words)
    (fun n => «append_planned$fuel» n rows plan.size.toUInt64 words)
    ((),words ++ #[code,arg,wordKind])

theorem transfer_word (base : CopyLoop) (o : Ops) (wrapping : Bool) (op : WordOp)
    (symbols : Unshadowed o wrapping op) (plan later words : U) (fi bi ii : UInt64)
    (fits : plan.size+6 < 2^64) :
    Transferred base o plan later words fi bi ii (spelling o wrapping op) binaryPlan.toUInt64 (request op) := by
  unfold Transferred
  rw [write_word o wrapping op symbols]
  exact copy_record base plan later words fi bi ii _ _ _ fits

theorem transfer_guard (base : CopyLoop) (o : Ops) (op : GuardOp) (symbols : GuardSymbol o op)
    (plan later words : U) (fi bi ii : UInt64) (fits : plan.size+6 < 2^64) :
    Transferred base o plan later words fi bi ii (guardKey o op) comparePlan.toUInt64 op.tag := by
  unfold Transferred
  rw [write_guard o op symbols]
  exact copy_record base plan later words fi bi ii _ _ _ fits

-- Compose the emitted equations at the record index chosen by the
-- enclosing site dispatcher. The two independent prefixes are the
-- preceding plan records and the earlier words of the body packet.
structure Place where
  ops : Ops
  plan : U
  later : U
  words : U
  after : U
  fi : UInt64
  bi : UInt64
  ii : UInt64

def rowsAt (p : Place) (key : UInt32) :=
  («Ops::plan_word» p.ops p.plan p.fi p.bi p.ii key true wordKind).2 ++ p.later

def execute (p : Place) (key : UInt32) (base : CopyLoop) (s : Seeds)
    (b : SessionBuilder) (opt : Bool) (x y : Value) (n : Nat) :=
  let data := copyAt base n (rowsAt p key) p.plan.size.toUInt64 p.words
  packetAt s n b ⟨data.2 ++ p.after,p.words.size.toUInt64⟩ opt x y

noncomputable def reported (p : Place) (key : UInt32)
    (b : SessionBuilder) (opt : Bool) (x y : Value) (n : Nat) :
    Option (Value × SessionBuilder × Words) := do
  let data ← «append_planned$fuel» n (rowsAt p key) p.plan.size.toUInt64 p.words
  «planned_packet$fuel» n b ⟨data.2 ++ p.after,p.words.size.toUInt64⟩ opt x y

def past (p : Place) (code arg : UInt64) : Words :=
  ⟨p.words ++ #[code,arg,wordKind] ++ p.after,(p.words.size+3).toUInt64⟩

theorem dispatch (p : Place) (key : UInt32) (base : CopyLoop) (s : Seeds)
    (b : SessionBuilder) (opt : Bool) (x y : Value) (code arg : UInt64)
    (moved : Transferred base p.ops p.plan p.later p.words p.fi p.bi p.ii key code arg)
    (out : Value × SessionBuilder × Words)
    (read : Stable
      (fun n => packetAt s n b (packet p.words p.after code arg wordKind) opt x y)
      (fun n => «planned_packet$fuel» n b (packet p.words p.after code arg wordKind) opt x y) out) :
    Stable (execute p key base s b opt x y) (reported p key b opt x y) out := by
  obtain ⟨first,copy⟩ := moved
  obtain ⟨second,finish⟩ := read
  refine ⟨max first second,?_⟩
  intro n hn
  obtain ⟨data,report⟩ := copy n (by omega)
  dsimp only at data report
  unfold execute reported rowsAt
  rw [data,report]
  exact finish n (by omega)

theorem emit_word (p : Place) (base : CopyLoop) (s : Seeds) (wrapping : Bool) (op : WordOp)
    (symbols : Unshadowed p.ops wrapping op)
    (table : p.plan.size+6 < 2^64) (body : p.words.size+3 < 2^64)
    (b : SessionBuilder) (free : Space b) (env : UInt32 → UInt64)
    (room : Available (state b env) 1) (x y : Value) (l r : UInt64)
    (left : SSAWord (state b env) x.id l) (right : SSAWord (state b env) y.id r) (opt : Bool) :
    let key := spelling p.ops wrapping op
    ∃ out, Stable (execute p key base s b opt x y) (reported p key b opt x y)
      (out.1,out.2,past p binaryPlan.toUInt64 (request op)) ∧
      is_invalid out.1 = false ∧ out.2.helpers = b.helpers ∧
      out.2.raw.position = b.raw.position ∧ observeWord env (unpack out) = WordOp.value l r op := by
  have copy := transfer_word base p.ops wrapping op symbols p.plan p.later p.words p.fi p.bi p.ii table
  obtain ⟨out,run,evidence⟩ :=
    packet_word s b free env room op x y l r left right opt p.words p.after body
  exact ⟨out,dispatch p _ base s b opt x y _ _ copy _ run,evidence⟩

theorem emit_guard (p : Place) (base : CopyLoop) (s : Seeds) (op : GuardOp)
    (symbols : GuardSymbol p.ops op)
    (table : p.plan.size+6 < 2^64) (body : p.words.size+3 < 2^64)
    (b : SessionBuilder) (free : Space b) (env : UInt32 → UInt64)
    (room : Available (state b env) 2) (x y : Value) (l r : UInt64)
    (left : SSAWord (state b env) x.id l) (right : SSAWord (state b env) y.id r) (opt : Bool) :
    let key := guardKey p.ops op
    ∃ last cmp ext, Inputs s b last x y opt ∧
      Generated last.raw (compareData last.raw op.code x.id) #[x.id,y.id]
        (truthy («Builder::ty_of» last.raw x.id)) cmp ∧
      Generated cmp.2 (row convertCat extendUnsigned scalar64) #[cmp.1] scalar64 ext ∧
      Stable (execute p key base s b opt x y) (reported p key b opt x y)
        ((combine last ext).1,(combine last ext).2,past p comparePlan.toUInt64 op.tag) ∧
      is_invalid (combine last ext).1 = false ∧
      last.helpers = b.helpers ∧ ext.2.position = b.raw.position ∧
      readComparison env cmp (combine last ext) = some (asWord (GuardOp.test l r op)) := by
  have copy := transfer_guard base p.ops op symbols p.plan p.later p.words p.fi p.bi p.ii table
  obtain ⟨last,cmp,ext,inputs,generated,wide,run,evidence⟩ :=
    packet_guard s b free env room op x y l r left right opt p.words p.after body
  exact ⟨last,cmp,ext,inputs,generated,wide,dispatch p _ base s b opt x y _ _ copy _ run,evidence⟩

end Resumption.Vesper.Scalar
