namespace Resumption.Vesper.Scalar
open ResumeEquations Transfer

-- A hole and a query beyond the end of the sparse map both mean no
-- record. The largest UInt64 cannot grow an array by one more cell.
def lookup (m : U) (key : UInt64) := m[key.toNat]?.getD 0

theorem table_read (m : U) (key : UInt64) (fits : m.size < 2^64) :
    «at» m key = lookup m key := by
  have h : m.size.toUInt64.toNat = m.size := Nat.mod_eq_of_lt fits
  simp [«at»,UInt64.lt_iff_toNat_lt,h]
  split
  · unfold lookup
    simp only [u64_at,«$block_u64_at_0»,Id.run,pure]
    cases m[key.toNat]? <;> rfl
  · rename_i outside
    simp [lookup,Array.getElem?_eq_none (by omega : m.size ≤ key.toNat)]

theorem grow_exact (m : U) (n : UInt64) (fits : m.size < 2^64) :
    (grow m n).2 = m ++ Array.replicate (n.toNat - m.size) 0 := by
  have h : m.size.toUInt64.toNat = m.size := Nat.mod_eq_of_lt fits
  by_cases need : m.size < n.toNat
  · simp [grow,UInt64.lt_iff_toNat_lt,h,need]
  · simp [grow,UInt64.lt_iff_toNat_lt,h,need,Nat.sub_eq_zero_of_le (by omega : n.toNat ≤ m.size)]

theorem grow_keeps (m : U) (n key : UInt64) (fits : m.size < 2^64) :
    lookup (grow m n).2 key = lookup m key := by
  simp only [lookup,grow_exact m n fits,Array.getElem?_append,Array.getElem?_replicate]
  split
  · rfl
  · rename_i outside
    rw [Array.getElem?_eq_none (by omega : m.size ≤ key.toNat)]
    split <;> rfl

theorem write_slot (m : U) (i v : UInt64) (fits : m.size < 2^64) :
    («set» m i v).2.size < 2^64 ∧ ∀ key,
    lookup («set» m i v).2 key =
      if i = key ∧ i.toNat+1 < 2^64 then v else lookup m key := by
  let n := inc i
  let g := (grow m n).2
  have size : g.size = m.size + (n.toNat - m.size) := by
    simp [g,grow_exact m n fits]
  have ng : n.toNat < 2^64 := n.toNat_lt
  change (g.setIfInBounds i.toNat v).size < 2^64 ∧ ∀ key,
    lookup (g.setIfInBounds i.toNat v) key = _
  refine ⟨by rw [Array.size_setIfInBounds]; omega,?_⟩
  intro key
  have inside : i.toNat < g.size ↔ i.toNat+1 < 2^64 := by
    have eq : n.toNat = (i.toNat+1) % 2^64 := by
      change (i+1).toNat = _
      rw [UInt64.toNat_add]; rfl
    omega
  rw [← grow_keeps m n key fits]
  change lookup (g.setIfInBounds i.toNat v) key = if _ then _ else lookup g key
  simp only [lookup,Array.getElem?_setIfInBounds,UInt64.toNat_inj,inside]
  by_cases same : i = key
  · subst key
    by_cases ok : i.toNat+1 < 2^64
    · simp [ok]
    · have miss : g.size ≤ i.toNat := by omega
      simp [ok,Array.getElem?_eq_none miss]
  · simp [same]

abbrev RecordLoop := U → UInt64 → UInt64 → UInt64 → U → Program → UInt64 → U

def indexLoop (base : RecordLoop) : Nat → RecordLoop
  | 0 => base
  | n+1 => openRecords1 (indexLoop base n)

structure SiteMap where
  program : Program
  plan : U
  blockBase : UInt64
  first : UInt64

def rowKey (a : SiteMap) (r : UInt64) :=
  let bi := u64_at a.plan (inc r)
  let ii := u64_at a.plan (add r 2)
  let row := «Program::block» a.program (add a.blockBase bi)
  add row.i0 ii - a.first

def putRow (a : SiteMap) (r : UInt64) (m : U) := («set» m (rowKey a r) (inc r)).2

def indexRows (a : SiteMap) : Nat → UInt64 → U → U
  | 0, _, m => m
  | n+1, r, m => indexRows a n (add r 6) (putRow a r m)

def recordAt (base : RecordLoop) (a : SiteMap) (start stop : UInt64) (k : Nat) :=
  openRecords (indexLoop base k) a.program a.plan a.blockBase a.first start stop

theorem next_row (r : UInt64) (fits : r.toNat + 6 < 2^64) :
    (add r 6).toNat = r.toNat + 6 := by
  change (r + 6).toNat = _
  rw [UInt64.toNat_add]
  exact Nat.mod_eq_of_lt fits

-- A complete interval of any finite number of records. No assumption
-- that the keys are sorted, unique or in the order of basic blocks.
theorem index_loop (base : RecordLoop) (a : SiteMap) (n : Nat) (r stop : UInt64)
    (span : r.toNat + 6*n = stop.toNat) (m : U) (depth fuel : Nat)
    (enough : n+1 ≤ depth) (time : 3*n+3 ≤ fuel) :
    indexLoop base depth m r a.blockBase a.first a.plan a.program stop = indexRows a n r m ∧
    «$block_plan_records_1$fuel» fuel m r a.blockBase a.first a.plan a.program stop =
      some (indexRows a n r m) := by
  induction n generalizing r m depth fuel with
  | zero =>
    obtain _|k := depth
    · omega
    obtain ⟨f,h⟩ := Nat.exists_eq_add_of_le (show 3 ≤ fuel by omega)
    rw [Nat.add_comm] at h
    subst fuel
    have done : r ≥ stop := by rw [ge_iff_le,UInt64.le_iff_toNat_le]; omega
    simp only [indexLoop,openRecords1,indexRows,«$block_plan_records_1$fuel»,
      decide_eq_true done,ite_true]
    exact ⟨rfl,rfl⟩
  | succ n ih =>
    obtain _|k := depth
    · omega
    obtain ⟨f,h⟩ := Nat.exists_eq_add_of_le (show 3 ≤ fuel by omega)
    rw [Nat.add_comm] at h
    subst fuel
    have more : ¬r ≥ stop := by rw [ge_iff_le,UInt64.le_iff_toNat_le]; omega
    have tail : (add r 6).toNat + 6*n = stop.toNat := by
      rw [next_row r (by have := stop.toNat_lt; omega)]
      omega
    have next := ih (add r 6) tail (putRow a r m) k f (by omega) (by omega)
    simp only [indexLoop,openRecords1,indexRows,«$block_plan_records_1$fuel»,
      «$block_plan_records_4$fuel»,«$block_plan_records_5$fuel»,decide_eq_false more,
      Bool.false_eq_true,ite_false]
    exact next

theorem records_exact (base : RecordLoop) (a : SiteMap) (n : Nat) (start stop : UInt64)
    (span : start.toNat + 6*n = stop.toNat) :
    Stable (recordAt base a start stop)
      (fun k => «plan_records$fuel» k a.program a.plan a.blockBase a.first start stop)
      (indexRows a n start #[]) := by
  refine ⟨3*n+5,?_⟩
  intro k hk
  obtain ⟨f,h⟩ := Nat.exists_eq_add_of_le (show 2 ≤ k by omega)
  rw [Nat.add_comm] at h
  subst k
  exact index_loop base a n start stop span #[] (f+2) f (by omega) (by omega)

def Absent (a : SiteMap) (key : UInt64) : Nat → UInt64 → Prop
  | 0, _ => True
  | n+1, r => rowKey a r ≠ key ∧ Absent a key n (add r 6)

theorem record_bound (a : SiteMap) (n : Nat) (r : UInt64) (m : U) (fits : m.size < 2^64) :
    (indexRows a n r m).size < 2^64 := by
  induction n generalizing r m with
  | zero => exact fits
  | succ n ih => exact ih (add r 6) (putRow a r m) (write_slot m _ _ fits).1

theorem untouched (a : SiteMap) (n : Nat) (r key : UInt64) (m : U) (fits : m.size < 2^64)
    (skip : Absent a key n r) : lookup (indexRows a n r m) key = lookup m key := by
  induction n generalizing r m with
  | zero => rfl
  | succ n ih =>
    rw [Absent] at skip
    rw [indexRows,ih (add r 6) (putRow a r m) (write_slot m _ _ fits).1 skip.2]
    unfold putRow
    rw [(write_slot m _ _ fits).2]
    simp [skip.1]

-- Earlier writes may include the same instruction. Only a subsequent
-- write can displace this one from the map.
theorem last_record (a : SiteMap) (priorCount laterCount : Nat) (start target key : UInt64)
    (aligned : start.toNat + 6*priorCount = target.toNat)
    (hit : rowKey a target = key) (room : key.toNat+1 < 2^64)
    (last : Absent a key laterCount (add target 6)) (m : U) (fits : m.size < 2^64) :
    lookup (indexRows a (priorCount+1+laterCount) start m) key = inc target := by
  induction priorCount generalizing start m with
  | zero =>
    have aligned' : start = target := UInt64.toNat_inj.mp (by omega)
    subst start
    rw [Nat.zero_add,Nat.add_comm 1,indexRows]
    rw [untouched a laterCount (add target 6) key (putRow a target m) (write_slot m _ _ fits).1 last]
    unfold putRow
    rw [(write_slot m _ _ fits).2]
    simp [hit,room]
  | succ n ih =>
    have next : (add start 6).toNat + 6*n = target.toNat := by
      rw [next_row start (by have := target.toNat_lt; omega)]
      omega
    rw [show n+1+1+laterCount = n+1+laterCount+1 by omega,indexRows]
    exact ih _ next _ (write_slot m _ _ fits).1

abbrev absentOffset : UInt64 := 18446744073709551615

theorem offset_exact (m : U) (first x : UInt64) (fits : m.size < 2^64) :
    plan_offset m first x =
      (x-first,if lookup m (x-first) = 0 then absentOffset else lookup m (x-first)-1) := by
  simp [plan_offset,table_read m _ fits,absentOffset]
  split <;> rfl

def locate (base : RecordLoop) (a : SiteMap) (start stop x : UInt64) (n : Nat) :=
  plan_offset (recordAt base a start stop n) a.first x

noncomputable def locationFuel (a : SiteMap) (start stop x : UInt64) (n : Nat) :
    Option (UInt64 × UInt64) := do
  let m ← «plan_records$fuel» n a.program a.plan a.blockBase a.first start stop
  pure (plan_offset m a.first x)

theorem locate_record (base : RecordLoop) (a : SiteMap) (n : Nat) (start stop x : UInt64)
    (span : start.toNat + 6*n = stop.toNat) :
    let item := lookup (indexRows a n start #[]) (x-a.first)
    Stable (locate base a start stop x) (locationFuel a start stop x)
      (x-a.first,if item = 0 then absentOffset else item-1) := by
  obtain ⟨bound,run⟩ := records_exact base a n start stop span
  intro item
  refine ⟨bound,?_⟩
  intro k hk
  obtain ⟨exec,fuel⟩ := run k hk
  dsimp only at fuel
  have result := offset_exact _ a.first x (record_bound a n start #[] (by decide))
  unfold locate locationFuel
  rw [exec,fuel]
  exact ⟨result,congrArg some result⟩

theorem locate_miss (base : RecordLoop) (a : SiteMap) (n : Nat) (start stop x : UInt64)
    (span : start.toNat + 6*n = stop.toNat) (none : Absent a (x-a.first) n start) :
    Stable (locate base a start stop x) (locationFuel a start stop x) (x-a.first,absentOffset) := by
  have result := locate_record base a n start stop x span
  dsimp only at result
  rw [untouched a n start _ #[] (by decide) none] at result
  simpa [lookup] using result

theorem locate_hit (base : RecordLoop) (a : SiteMap) (before after : Nat)
    (start stop target x : UInt64)
    (aligned : start.toNat + 6*before = target.toNat)
    (complete : target.toNat + 6*(1+after) = stop.toNat)
    (hit : rowKey a target = x-a.first) (room : (x-a.first).toNat+1 < 2^64)
    (last : Absent a (x-a.first) after (add target 6)) :
    Stable (locate base a start stop x) (locationFuel a start stop x) (x-a.first,target) := by
  have result := locate_record base a (before+1+after) start stop x (by omega)
  have nonzero : inc target ≠ 0 := by
    have below : target.toNat+1 < 2^64 := by have := stop.toNat_lt; omega
    change target + 1 ≠ 0
    intro eq
    have h := congrArg UInt64.toNat eq
    rw [UInt64.toNat_add,show (1:UInt64).toNat = 1 from rfl,Nat.mod_eq_of_lt below,
      show (0:UInt64).toNat = 0 from rfl] at h
    omega
  dsimp only at result
  rw [last_record a before after start target _ aligned hit room last #[] (by decide),
    ite_eq_right nonzero,show inc target - 1 = target from UInt64.add_sub_cancel _ _] at result
  exact result

theorem stored_site (plan later : U) (fi bi ii code arg pack : UInt64)
    (fits : plan.size + 6 < 2^64) :
    let data := site plan fi bi ii ++ #[code,arg,pack] ++ later
    u64_at data (inc plan.size.toUInt64) = bi ∧ u64_at data (add plan.size.toUInt64 2) = ii := by
  intro data
  have pos : plan.size.toUInt64.toNat = plan.size := Nat.mod_eq_of_lt (by omega)
  have first : (inc plan.size.toUInt64).toNat = plan.size+1 := by
    change (plan.size.toUInt64 + 1).toNat = _
    rw [UInt64.toNat_add,pos,show (1:UInt64).toNat = 1 from rfl,Nat.mod_eq_of_lt (by omega)]
  have second : (add plan.size.toUInt64 2).toNat = plan.size+2 := by
    change (plan.size.toUInt64 + 2).toNat = _
    rw [UInt64.toNat_add,pos,show (2:UInt64).toNat = 2 from rfl,Nat.mod_eq_of_lt (by omega)]
  have row (n : Nat) (bound : n < 3) : data[plan.size+n]? = (site plan fi bi ii)[plan.size+n]? := by
    dsimp only [data]
    rw [Array.getElem?_append_left (by simp [site]; omega),Array.getElem?_append_left (by simp [site]; omega)]
  have one : data[plan.size+1]? = some bi := by
    rw [row 1 (by decide)]
    simp [site,Array.getElem_push]
  have two : data[plan.size+2]? = some ii := by
    rw [row 2 (by decide)]
    simp [site,Array.getElem_push]
  simp only [u64_at,«$block_u64_at_0»,first,second,one,two]
  exact ⟨rfl,rfl⟩

structure Index where
  program : Program
  fnRow : FnRow
  start : UInt64
  stop : UInt64
  before : Nat
  after : Nat

def firstInst (i : Index) := («Program::block» i.program i.fnRow.b0).i0

def targetBlock (i : Index) (p : Place) :=
  «Program::block» i.program (add i.fnRow.b0 p.bi)

def targetInst (i : Index) (p : Place) := add (targetBlock i p).i0 p.ii

def mapAt (i : Index) (p : Place) (key : UInt32) : SiteMap :=
  ⟨i.program,rowsAt p key,i.fnRow.b0,firstInst i⟩

-- The hit uses the two coordinate words written by plan_word and
-- Program.block on the actual block table. The Plan row may be followed
-- by any suffix. The returned instruction is the one queried by Body.
theorem record_key (i : Index) (p : Place) (key : UInt32) (code arg : UInt64)
    (selected : «Ops::word_request» p.ops key true = some (code,arg))
    (fits : p.plan.size+6 < 2^64) :
    rowKey (mapAt i p key) p.plan.size.toUInt64 = targetInst i p - firstInst i := by
  have h := stored_site p.plan p.later p.fi p.bi p.ii code arg wordKind fits
  dsimp only [mapAt,rowKey,rowsAt]
  rw [write_exact,selected]
  dsimp only
  rw [h.1,h.2]
  rfl

structure Positioned (i : Index) (p : Place) (key : UInt32) : Prop where
  aligned : i.start.toNat + 6*i.before = p.plan.size
  complete : p.plan.size + 6*(1+i.after) = i.stop.toNat
  ordered : firstInst i ≤ (targetBlock i p).i0
  valid : p.ii < (targetBlock i p).ic
  bounded : (targetBlock i p).i0.toNat + (targetBlock i p).ic.toNat < 2^64
  last : Absent (mapAt i p key) (targetInst i p - firstInst i) i.after (add p.plan.size.toUInt64 6)

theorem Positioned.room {i : Index} {p : Place} {key : UInt32} (ok : Positioned i p key) :
    (targetInst i p-firstInst i).toNat + 1 < 2^64 := by
  have ord := UInt64.le_iff_toNat_le.mp ok.ordered
  have valid := UInt64.lt_iff_toNat_lt.mp ok.valid
  have limit := ok.bounded
  have target : (targetInst i p).toNat = (targetBlock i p).i0.toNat + p.ii.toNat := by
    change ((targetBlock i p).i0 + p.ii).toNat = _
    rw [UInt64.toNat_add,Nat.mod_eq_of_lt (by omega)]
  rw [UInt64.toNat_sub_of_le _ _ (UInt64.le_iff_toNat_le.mpr (by omega))]
  omega

theorem Positioned.fits {i : Index} {p : Place} {key : UInt32} (ok : Positioned i p key) :
    p.plan.size+6 < 2^64 := by
  have := ok.complete
  have := i.stop.toNat_lt
  omega

theorem selected_index (base : RecordLoop) (i : Index) (p : Place) (key : UInt32)
    (code arg : UInt64) (selected : «Ops::word_request» p.ops key true = some (code,arg))
    (ok : Positioned i p key) :
    Stable (locate base (mapAt i p key) i.start i.stop (targetInst i p))
      (locationFuel (mapAt i p key) i.start i.stop (targetInst i p))
      (targetInst i p-firstInst i,p.plan.size.toUInt64) := by
  have position : p.plan.size.toUInt64.toNat = p.plan.size := Nat.mod_eq_of_lt (by have := ok.fits; omega)
  exact locate_hit base (mapAt i p key) i.before i.after i.start i.stop p.plan.size.toUInt64 (targetInst i p)
    (ok.aligned.trans position.symm) (by rw [position]; exact ok.complete)
    (record_key i p key code arg selected ok.fits) ok.room ok.last

-- The copy reads the offset from the emitted lookup. The composed
-- execution quantifies over both loop seeds.
def indexed (i : Index) (seed : RecordLoop) (p : Place) (key : UInt32) (base : CopyLoop)
    (s : Seeds) (b : SessionBuilder) (opt : Bool) (x y : Value) (n : Nat) :=
  let pos := locate seed (mapAt i p key) i.start i.stop (targetInst i p) n
  let data := copyAt base n (rowsAt p key) pos.2 p.words
  packetAt s n b ⟨data.2 ++ p.after,p.words.size.toUInt64⟩ opt x y

noncomputable def indexedFuel (i : Index) (p : Place) (key : UInt32)
    (b : SessionBuilder) (opt : Bool) (x y : Value) (n : Nat) :
    Option (Value × SessionBuilder × Words) := do
  let pos ← locationFuel (mapAt i p key) i.start i.stop (targetInst i p) n
  let data ← «append_planned$fuel» n (rowsAt p key) pos.2 p.words
  «planned_packet$fuel» n b ⟨data.2 ++ p.after,p.words.size.toUInt64⟩ opt x y

theorem indexed_dispatch (i : Index) (seed : RecordLoop) (p : Place) (key : UInt32)
    (code arg : UInt64) (selected : «Ops::word_request» p.ops key true = some (code,arg))
    (ok : Positioned i p key) (base : CopyLoop) (s : Seeds) (b : SessionBuilder)
    (opt : Bool) (x y : Value) (out : Value × SessionBuilder × Words)
    (run : Stable (execute p key base s b opt x y) (reported p key b opt x y) out) :
    Stable (indexed i seed p key base s b opt x y) (indexedFuel i p key b opt x y) out := by
  obtain ⟨first,read⟩ := selected_index seed i p key code arg selected ok
  obtain ⟨second,finish⟩ := run
  refine ⟨max first second,?_⟩
  intro n hn
  obtain ⟨exec,fuel⟩ := read n (by omega)
  unfold indexed indexedFuel
  rw [exec,fuel]
  exact finish n (by omega)

theorem indexed_word (i : Index) (seed : RecordLoop) (p : Place) (base : CopyLoop) (s : Seeds) (wrapping : Bool) (op : WordOp)
    (symbols : Unshadowed p.ops wrapping op)
    (pos : Positioned i p (spelling p.ops wrapping op)) (body : p.words.size+3 < 2^64)
    (b : SessionBuilder) (free : Space b) (env : UInt32 → UInt64)
    (room : Available (state b env) 1) (x y : Value) (l r : UInt64)
    (left : SSAWord (state b env) x.id l) (right : SSAWord (state b env) y.id r) (opt : Bool) :
    let key := spelling p.ops wrapping op
    ∃ out, Stable (indexed i seed p key base s b opt x y) (indexedFuel i p key b opt x y)
      (out.1,out.2,past p binaryPlan.toUInt64 (request op)) ∧
      is_invalid out.1 = false ∧ out.2.helpers = b.helpers ∧
      out.2.raw.position = b.raw.position ∧ observeWord env (unpack out) = WordOp.value l r op := by
  have selected := producer_word p.ops wrapping op symbols
  obtain ⟨out,run,evidence⟩ :=
    emit_word p base s wrapping op symbols pos.fits body b free env room x y l r left right opt
  exact ⟨out,indexed_dispatch i seed p _ _ _ selected pos base s b opt x y _ run,evidence⟩

theorem indexed_guard (i : Index) (seed : RecordLoop) (p : Place) (base : CopyLoop) (s : Seeds) (op : GuardOp)
    (symbols : GuardSymbol p.ops op)
    (pos : Positioned i p (guardKey p.ops op)) (body : p.words.size+3 < 2^64)
    (b : SessionBuilder) (free : Space b) (env : UInt32 → UInt64)
    (room : Available (state b env) 2) (x y : Value) (l r : UInt64)
    (left : SSAWord (state b env) x.id l) (right : SSAWord (state b env) y.id r) (opt : Bool) :
    let key := guardKey p.ops op
    ∃ last cmp ext, Inputs s b last x y opt ∧
      Generated last.raw (compareData last.raw op.code x.id) #[x.id,y.id]
        (truthy («Builder::ty_of» last.raw x.id)) cmp ∧
      Generated cmp.2 (row convertCat extendUnsigned scalar64) #[cmp.1] scalar64 ext ∧
      Stable (indexed i seed p key base s b opt x y) (indexedFuel i p key b opt x y)
        ((combine last ext).1,(combine last ext).2,past p comparePlan.toUInt64 op.tag) ∧
      is_invalid (combine last ext).1 = false ∧
      last.helpers = b.helpers ∧ ext.2.position = b.raw.position ∧
      readComparison env cmp (combine last ext) = some (asWord (GuardOp.test l r op)) := by
  have selected := producer_guard p.ops op symbols
  obtain ⟨last,cmp,ext,inputs,generated,wide,run,evidence⟩ :=
    emit_guard p base s op symbols pos.fits body b free env room x y l r left right opt
  exact ⟨last,cmp,ext,inputs,generated,wide,indexed_dispatch i seed p _ _ _ selected pos base s b opt x y _ run,evidence⟩

end Resumption.Vesper.Scalar
