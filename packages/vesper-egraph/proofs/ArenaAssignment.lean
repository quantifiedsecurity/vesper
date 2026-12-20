namespace Resumption.Vesper.Scalar
open ResumeEquations Transfer Temporaries

abbrev HomeLoop := UInt64 → UInt64 → Body → UInt64

def homeSteps (base : HomeLoop) : Nat → HomeLoop
  | 0 => base
  | n+1 => openField1 (homeSteps base n)

abbrev homeStride : Nat := 4

-- The field table uses the leading word of each record and stops at
-- the first matching destination, even if the last row is incomplete.
def firstHome (table : U) (dest : UInt64) : Nat → Nat → UInt64
  | 0,_ => absentOffset
  | n+1,i => if table[i]? = some dest then i.toUInt64 else firstHome table dest n (i+homeStride)

theorem word_index (s : U) (i x : UInt64) (inside : i.toNat < s.size) :
    (word_at s i = x) = (s[i.toNat]? = some x) := by
  simp only [word_at,«$block_word_at_0»,Array.getElem?_eq_getElem inside,Option.some.injEq]
  rfl

theorem home_scan (base : HomeLoop) (body : Body) (dest : UInt64) (n : Nat) (i : UInt64)
    (covers : body.fhomes.size ≤ i.toNat+homeStride*n)
    (tight : i.toNat+homeStride*n < body.fhomes.size+homeStride)
    (fits : i.toNat+homeStride*n < 2^64) (depth fuel : Nat)
    (enough : n+1 ≤ depth) (time : 5*n+2 ≤ fuel) :
    homeSteps base depth i dest body = firstHome body.fhomes dest n i.toNat ∧
    «$block_Body::field_home_1$fuel» fuel i dest body =
      some (firstHome body.fhomes dest n i.toNat) := by
  unfold homeStride at *
  have bound : body.fhomes.size.toUInt64.toNat = body.fhomes.size := Nat.mod_eq_of_lt (by omega)
  induction n generalizing i depth fuel with
  | zero =>
    obtain _|k := depth
    · omega
    obtain ⟨f,h⟩ := Nat.exists_eq_add_of_le (show 2 ≤ fuel by omega)
    rw [Nat.add_comm] at h
    subst fuel
    have done : i ≥ body.fhomes.size.toUInt64 := by rw [ge_iff_le,UInt64.le_iff_toNat_le]; omega
    simp only [homeSteps,openField1,«$block_Body::field_home_1$fuel»,decide_eq_true done,ite_true]
    exact ⟨rfl,rfl⟩
  | succ n ih =>
    obtain _|k := depth
    · omega
    obtain ⟨f,h⟩ := Nat.exists_eq_add_of_le (show 5 ≤ fuel by omega)
    rw [Nat.add_comm] at h
    subst fuel
    have more : ¬ i ≥ body.fhomes.size.toUInt64 := by rw [ge_iff_le,UInt64.le_iff_toNat_le]; omega
    have inc : (i+4).toNat = i.toNat + homeStride := by
      rw [UInt64.toNat_add]
      change (i.toNat + 4) % _ = i.toNat + 4
      exact Nat.mod_eq_of_lt (by omega)
    simp only [homeSteps,openField1,firstHome,«$block_Body::field_home_1$fuel»,
      «$block_Body::field_home_4$fuel»,«$block_Body::field_home_5$fuel»,
      «$block_Body::field_home_8$fuel»,«$block_Body::field_home_9$fuel»,
      decide_eq_false more,Bool.false_eq_true,ite_false,beq_iff_eq,
      word_index _ _ _ (show i.toNat < body.fhomes.size by omega)]
    by_cases hit : body.fhomes[i.toNat]? = some dest <;>
      simp only [hit,ite_true,ite_false,Id.run,pure]
    · exact ⟨by simp,by simp [«$block_Body::field_home_7$fuel»]⟩
    · rw [← inc]
      unfold homeStride at inc
      exact ih (i+4) (by omega) (by omega) (by omega) k f (by omega) (by omega)

def homeRows (body : Body) := (body.fhomes.size + homeStride - 1) / homeStride

def homeFor (body : Body) (dest : UInt64) := firstHome body.fhomes dest (homeRows body) 0

theorem home_exact (base : HomeLoop) (body : Body) (dest : UInt64)
    (fits : homeStride * homeRows body < 2^64) :
    Stable (fun k => openField (homeSteps base k) body dest)
      (fun k => «Body::field_home$fuel» k body dest) (homeFor body dest) := by
  refine ⟨5 * homeRows body + 4,?_⟩
  intro k hk
  obtain ⟨f,h⟩ := Nat.exists_eq_add_of_le (show 2 ≤ k by omega)
  rw [Nat.add_comm] at h
  subst k
  exact home_scan base body dest (homeRows body) 0
    (by rw [UInt64.toNat_zero]; unfold homeRows homeStride; omega) (by rw [UInt64.toNat_zero]; unfold homeRows homeStride; omega)
    (by simpa only [UInt64.toNat_zero,Nat.zero_add] using fits) (f+2) f (by omega) (by omega)

abbrev PlaceLoop := UInt64 → UInt64 → U → UInt64 → Bool

def placeSteps (base : PlaceLoop) : Nat → PlaceLoop
  | 0 => base
  | n+1 => openListed1 (placeSteps base n)

def placedAt (base : PlaceLoop) (k : Nat) := openPlaced (openListed (placeSteps base k))

def listedFrom (s : U) (dest : UInt64) : Nat → Nat → Bool
  | 0,_ => false
  | n+1,i => if s[i]? = some dest then true else listedFrom s dest n (i+1)

theorem listed_iff (s : U) (dest : UInt64) (n i : Nat) :
    listedFrom s dest n i = true ↔ ∃ j, i ≤ j ∧ j < i+n ∧ s[j]? = some dest := by
  induction n generalizing i with
  | zero => simp [listedFrom]; intro j lo hi; omega
  | succ n ih =>
    by_cases matchId : s[i]? = some dest
    · exact ⟨fun _ => ⟨i, Nat.le_refl i,by omega,matchId⟩,fun _ => by simp [listedFrom,matchId]⟩
    simp only [listedFrom,matchId,ite_false,ih]
    constructor
    · rintro ⟨j,lo,hi,atJ⟩
      exact ⟨j,by omega,by omega,atJ⟩
    · rintro ⟨j,lo,hi,atJ⟩
      have : i ≠ j := by rintro rfl; contradiction
      exact ⟨j,by omega,by omega,atJ⟩

theorem listed_scan (base : PlaceLoop) (s : U) (dest : UInt64) (n : Nat) (i stop : UInt64)
    (span : i.toNat+n = stop.toNat) (inside : stop.toNat ≤ s.size)
    (depth fuel : Nat) (enough : n+1 ≤ depth) (time : 5*n+2 ≤ fuel) :
    placeSteps base depth i stop s dest = listedFrom s dest n i.toNat ∧
    «$block_listed_1$fuel» fuel i stop s dest = some (listedFrom s dest n i.toNat) := by
  induction n generalizing i depth fuel with
  | zero =>
    obtain _|k := depth
    · omega
    obtain ⟨f,h⟩ := Nat.exists_eq_add_of_le (show 2 ≤ fuel by omega)
    rw [Nat.add_comm] at h
    subst fuel
    have done : ¬ i < stop := by rw [UInt64.lt_iff_toNat_lt]; omega
    simp only [placeSteps,openListed1,«$block_listed_1$fuel»,decide_eq_false done,
      Bool.false_eq_true,ite_false]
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
    simp only [placeSteps,openListed1,listedFrom,«$block_listed_1$fuel»,«$block_listed_2$fuel»,
      «$block_listed_5$fuel»,«$block_listed_6$fuel»,«$block_listed_8$fuel»,
      decide_eq_true more,ite_true,beq_iff_eq,word_index _ _ _ (show i.toNat < s.size by omega)]
    by_cases hit : s[i.toNat]? = some dest <;> simp only [hit,ite_true,ite_false,Id.run,pure]
    · exact ⟨trivial,rfl⟩
    · rw [← inc]
      exact ih (i+1) (by omega) k f (by omega) (by omega)

def placement (body : Body) (dest : UInt64) := listedFrom body.placed dest body.placed.size 0

theorem placed_exact (base : PlaceLoop) (body : Body) (dest : UInt64)
    (fits : body.placed.size < 2^64) :
    Stable (fun k => placedAt base k body dest)
      (fun k => «Body::is_placed$fuel» k body dest) (placement body dest) := by
  refine ⟨5 * body.placed.size + 5,?_⟩
  intro k hk
  obtain ⟨f,h⟩ := Nat.exists_eq_add_of_le (show 3 ≤ k by omega)
  rw [Nat.add_comm] at h
  subst k
  have bound : body.placed.size.toUInt64.toNat = body.placed.size := Nat.mod_eq_of_lt fits
  obtain ⟨a,b⟩ := listed_scan base body.placed dest body.placed.size 0 body.placed.size.toUInt64
    (by rw [UInt64.toNat_zero]; omega) (by omega) (f+3) f (by omega) (by omega)
  refine ⟨a,?_⟩
  simp only [«Body::is_placed$fuel»,«listed$fuel»,«$block_listed_0$fuel»,b]
  rfl

def bodyCoerceAt (s : Seeds) (k : Nat) :=
  let conv := convertAt s k
  openBodyCoerce (coerceAt s k) (openInsIreduce conv) (openInsSextend conv) (openx conv)

theorem word_post (s : Seeds) (b : SessionBuilder) (v : Value) (optimize : Bool) :
    Stable (fun k => bodyCoerceAt s k b v wordKind optimize)
      (fun k => «body_coerce$fuel» k b v wordKind optimize) (v,b) := by
  refine ⟨3,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+3 := ⟨k-3,by omega⟩
  exact ⟨rfl,rfl⟩

def updateLocal (b : SessionBuilder) (out : Ssa) :=
  {b with raw := {b.raw with ssa := out}}

def localWrite (s : Seeds) (k : Nat) := openj (defineVar s.tables k)

theorem local_write (s : Seeds) (b : SessionBuilder) (reg : Var) (v : Value)
    (ready : Ready b.raw) (small : b.raw.f.vals.size < 2^64)
    (position : b.raw.position ≠ invalid) (table : ReadyTable b.raw.ssa)
    (live : Live b.raw v.id)
    (decl : b.raw.var_types[(w reg.id).toNat]? = some («Func::value_type» b.raw.f v.id)) :
    ∃ out, Defined b.raw.ssa out reg.id b.raw.position v.id ∧
      Stable (fun k => localWrite s k b reg v)
        (fun k => «def_var$fuel» k b reg v) ((),updateLocal b out) := by
  obtain ⟨out,stored,write⟩ := define_read s.tables b.raw.ssa table reg.id v.id b.raw.position position
  obtain ⟨q,run⟩ := assign s.tables b.raw ready small position reg.id v.id _ live.valid decl
    live.type rfl out stored write
  refine ⟨out,stored,q+1,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+1 := ⟨k-1,by omega⟩
  constructor
  · simp only [localWrite,openj,(run (m+1) (by omega)).1]
    rfl
  · simp only [«def_var$fuel»,(run m (by omega)).2,Option.bind_eq_bind,Option.bind_some]
    rfl

structure Publication where
  fields : HomeLoop
  placed : PlaceLoop
  seeds : Seeds

def publishAt (p : Publication) (k : Nat) :=
  openPublish (openField (homeSteps p.fields k)) (placedAt p.placed k)
    (bodyCoerceAt p.seeds k) (localWrite p.seeds k)

def cacheResult (body : Body) (dest : UInt64) (v : Value) :=
  {body with values := body.values.setIfInBounds dest.toNat v.id}

def permitted (body : Body) (dest : UInt64) : Prop :=
  homeFor body dest = absentOffset ∨ placement body dest = true

structure FitsLookup (body : Body) : Prop where
  fields : homeStride * homeRows body < 2^64
  placed : body.placed.size < 2^64

def Publishes (p : Publication) (body : Body) (b : SessionBuilder) (dest post : UInt64)
    (replayed : Bool) (v : Value) (result : Bool × Body × SessionBuilder) :=
  Stable (fun k => publishAt p k body b dest post replayed v)
    (fun k => «Body::publish_result$fuel» k body b dest post replayed v) result

theorem rejected_field (p : Publication) (body : Body) (b : SessionBuilder)
    (dest post : UInt64) (replayed : Bool) (v : Value)
    (fits : FitsLookup body) (denied : ¬ permitted body dest) :
    Publishes p body b dest post replayed v (false,body,b) := by
  obtain ⟨q,field⟩ := home_exact p.fields body dest fits.fields
  obtain ⟨r,placed⟩ := placed_exact p.placed body dest fits.placed
  have present : homeFor body dest ≠ absentOffset := fun h => denied (.inl h)
  have blocked : placement body dest = false :=
    Bool.eq_false_iff.mpr (fun h => denied (.inr h))
  refine ⟨q+r+10,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+10 := ⟨k-10,by omega⟩
  simp only [publishAt,openPublish,«Body::publish_result$fuel»,
    «$block_Body::publish_result_0$fuel»,«$block_Body::publish_result_1$fuel»,
    «$block_Body::publish_result_3$fuel»,(field (m+10) (by omega)).1,(field (m+8) (by omega)).2,
    (placed (m+10) (by omega)).1,(placed (m+7) (by omega)).2,
    Option.bind_eq_bind,Option.bind_some,bne_iff_ne,← show absentOffset = 18446744073709551615 from rfl,
    ite_eq_left present,ite_true,blocked,Bool.not_false]
  exact ⟨rfl,rfl⟩

-- General conditional state update, parametrized by the precise post-coercion
-- result. No SSA update is required or inferred in the replay case.
theorem publish_effect (p : Publication) (body : Body) (b : SessionBuilder)
    (dest post : UInt64) (replayed : Bool) (v : Value)
    (fits : FitsLookup body) (allowed : permitted body dest)
    (converted : Value) (middle last : SessionBuilder) (midCtx : middle.helpers = b.helpers) (endCtx : last.helpers = b.helpers)
    (postValue : Stable (fun k => bodyCoerceAt p.seeds k b v post body.optimize)
      (fun k => «body_coerce$fuel» k b v post body.optimize) (converted,middle))
    (cached : replayed = true → last = middle)
    (assigned : replayed = false → Stable
      (fun k => localWrite p.seeds k middle (var_at body.registers dest) converted)
      (fun k => «def_var$fuel» k middle (var_at body.registers dest) converted) ((),last)) :
    Publishes p body b dest post replayed v (true,cacheResult body dest converted,last) := by
  obtain ⟨q,field⟩ := home_exact p.fields body dest fits.fields
  obtain ⟨r,placed⟩ := placed_exact p.placed body dest fits.placed
  obtain ⟨t,coerced⟩ := postValue
  obtain ⟨u,define⟩ : ∃ u : Nat, replayed = false → ∀ k ≥ u,
      localWrite p.seeds k middle (var_at body.registers dest) converted = ((),last) ∧
      «def_var$fuel» k middle (var_at body.registers dest) converted = some ((),last) := by
    by_cases h : replayed = false
    · obtain ⟨u,run⟩ := assigned h
      exact ⟨u,fun _ => run⟩
    · exact ⟨0,fun e => (h e).elim⟩
  refine ⟨q+r+t+u+10,?_⟩
  intro k hk
  obtain ⟨m,rfl⟩ : ∃ m, k = m+10 := ⟨k-10,by omega⟩
  by_cases missed : homeFor body dest = absentOffset
  case' pos =>
    simp only [publishAt,openPublish,«Body::publish_result$fuel»,
      «$block_Body::publish_result_0$fuel»,«$block_Body::publish_result_2$fuel»,
      «$block_Body::publish_result_3$fuel»,(field (m+10) (by omega)).1,(field (m+8) (by omega)).2,
      Option.bind_eq_bind,Option.bind_some,bne_iff_ne,← show absentOffset = 18446744073709551615 from rfl,
      missed,ne_eq,not_true_eq_false,ite_false,Bool.false_eq_true]
  case' neg =>
    have grant : placement body dest = true := allowed.resolve_left missed
    simp only [publishAt,openPublish,«Body::publish_result$fuel»,
      «$block_Body::publish_result_0$fuel»,«$block_Body::publish_result_1$fuel»,
      «$block_Body::publish_result_3$fuel»,(field (m+10) (by omega)).1,(field (m+8) (by omega)).2,
      (placed (m+10) (by omega)).1,(placed (m+7) (by omega)).2,Option.bind_eq_bind,Option.bind_some,
      bne_iff_ne,← show absentOffset = 18446744073709551615 from rfl,
      ite_eq_left missed,grant,Bool.not_true,Bool.false_eq_true,ite_false]
  all_goals
    simp only [«$block_Body::publish_result_5$fuel»,«$block_Body::publish_result_6$fuel»,
      (coerced (m+10) (by omega)).1,(coerced (m+4) (by omega)).2,commit_helpers b middle midCtx,Option.bind_eq_bind,Option.bind_some]
    cases h : replayed
    · simp only [«$block_Body::publish_result_8$fuel»,Bool.not_false,ite_true,
        (define h (m+10) (by omega)).1,(define h (m+3) (by omega)).2,commit_helpers middle last (endCtx.trans midCtx.symm),commit_helpers b last endCtx,Option.bind_eq_bind,Option.bind_some]
      exact ⟨rfl,rfl⟩
    · rw [cached h]
      exact ⟨rfl,rfl⟩

theorem cache_read (body : Body) (dest : UInt64) (v : Value)
    (valid : dest.toNat < body.values.size) :
    «Body::value» (cacheResult body dest v) dest = v := by
  change Value.mk (at32 (body.values.setIfInBounds dest.toNat v.id) dest) = v
  rw [(Transfer.access _ #[] dest).1,Array.getElem?_setIfInBounds]
  simp [valid]

theorem replay_cache (p : Publication) (body : Body) (b : SessionBuilder) (dest : UInt64)
    (v : Value) (fits : FitsLookup body) (allowed : permitted body dest) :
    Publishes p body b dest wordKind true v (true,cacheResult body dest v,b) :=
  publish_effect p body b dest wordKind true v fits allowed v b b
    rfl rfl (word_post p.seeds b v body.optimize) (fun _ => rfl) (by simp)

structure WriteSpace (b : SessionBuilder) (reg : Var) (v : Value) : Prop where
  ready : Ready b.raw
  writable : Writable b.raw
  small : b.raw.f.vals.size < 2^64
  table : ReadyTable b.raw.ssa
  idle : b.raw.ssa.call_kind.size = 0
  stack : b.raw.ssa.results.size < 2^64
  live : Live b.raw v.id
  decl : b.raw.var_types[(w reg.id).toNat]? = some («Func::value_type» b.raw.f v.id)

structure Delivered (p : Publication) (body : Body) (b : SessionBuilder)
    (dest : UInt64) (v : Value) (out : Ssa) : Prop where
  stored : Defined b.raw.ssa out (var_at body.registers dest).id b.raw.position v.id
  written : Publishes p body b dest wordKind false v
    (true,cacheResult body dest v,updateLocal b out)
  cached : «Body::value» (cacheResult body dest v) dest = v
  localName : LocalName (updateLocal b out).raw (var_at body.registers dest).id v.id
  observed : Stable (fun k => useAt p.seeds.resolver k (updateLocal b out) (var_at body.registers dest))
    (fun k => «use_var$fuel» k (updateLocal b out) (var_at body.registers dest))
    (v,afterUse (updateLocal b out))

theorem ordinary_write (p : Publication) (body : Body) (b : SessionBuilder) (dest : UInt64)
    (v : Value) (fits : FitsLookup body) (allowed : permitted body dest)
    (valid : dest.toNat < body.values.size) (ok : WriteSpace b (var_at body.registers dest) v) :
    ∃ out, Delivered p body b dest v out := by
  obtain ⟨out,stored,run⟩ := local_write p.seeds b (var_at body.registers dest) v ok.ready ok.small
    ok.writable.position ok.table ok.live ok.decl
  have save := publish_effect p body b dest wordKind false v fits allowed v b (updateLocal b out)
    rfl rfl (word_post p.seeds b v body.optimize) (by simp) (fun _ => run)
  obtain ⟨calls,results⟩ := saved_stacks stored
  have current : LocalName (updateLocal b out).raw (var_at body.registers dest).id v.id :=
    ⟨ok.ready,⟨ok.writable.position,ok.writable.openBlock,ok.writable.fits⟩,
      show out.call_kind.size = 0 by rw [calls,ok.idle],
      show out.results.size < 2^64 by rw [results]; exact ok.stack,
      ⟨_,ok.decl,ok.live.type⟩,stored.read,ok.live.valid.1⟩
  exact ⟨out,stored,save,cache_read body dest v valid,current,
    use_local p.seeds.resolver _ _ _ current⟩

theorem delivered_read (p : Publication) (body : Body) (b : SessionBuilder)
    (dest : UInt64) (v : Value) (out : Ssa) (done : Delivered p body b dest v out)
    (s : Access) (paired : body.tag_records.size % 2 = 0) (fits : body.tag_records.size < 2^64) :
    let cache := cacheResult body dest v
    let saved := updateLocal b out
    Stable (fun k => readAt s k cache saved dest)
      (fun k => «Body::read$fuel» k cache saved dest)
      ((),withRead cache dest v,afterUse saved) :=
  read_local s _ _ _ v paired fits done.localName

-- The two operand temporaries and destination may all require fresh
-- entries. Each definition may double the backing table before inserting.
structure Destination (b : SessionBuilder) (reg : Var) : Prop where
  range : ∃ bits, bits < 61 ∧ b.raw.ssa.keys.size = 2^bits
  spare : 3 ≤ b.raw.ssa.keys.count vacant
  declared : b.raw.var_types[(w reg.id).toNat]? = some scalar64

theorem two_remaining (b : SessionBuilder) (reg : Var) (room : Destination b reg)
    (two : TwoSlots b.raw.ssa) {out : Ssa} {x y v : UInt32}
    (saved : Defined b.raw.ssa out x y v) : TwoSlots out := by
  have ready := defined_again two saved
  obtain ⟨old,p,pre,_,valid,rfl⟩ := saved.placed
  obtain ⟨bits,less,power⟩ := room.range
  have size := room.spare
  have capacity : 3 ≤ b.raw.ssa.keys.size := Nat.le_trans size Array.count_le_size
  have bound : 3 ≤ old.keys.count vacant := by
    rcases pre.route with ⟨_,rfl⟩ | ⟨_,fresh⟩
    · exact size
    · have enough := fresh.full.vacancies
      rw [fresh.full.size] at enough
      omega
  obtain ⟨len,_⟩ := set_lengths old (key x y) p v
  refine ⟨ready,?_,?_⟩
  · rw [len]
    rcases pre.route with ⟨_,rfl⟩ | ⟨_,fresh⟩
    · exact ⟨bits,by omega,power⟩
    · exact ⟨bits+1,by omega,by rw [fresh.full.size,power,Nat.pow_succ]⟩
  · unfold install
    split
    · exact Nat.le_trans (by decide : 2 ≤ 3) bound
    · simp only [Array.setIfInBounds,valid,dite_true,Array.count_set]
      split <;> split <;> omega

theorem walk_destination (src : UInt64 → UInt64) (val : UInt64 → Value)
    (n : Nat) (i : UInt64) (body : Body) (b : SessionBuilder) (reg : Var)
    (dest : Destination b reg) (ready : Ready b.raw) (ok : Writable b.raw) :
    Destination (walk src val n i body b).2.2 reg := by
  induction n generalizing i body b with
  | zero => exact dest
  | succ n ih =>
    have next := kept_after b ready ok
    apply ih (i+1) (withRead body (src i) (val (src i))) (afterUse b) _ next.ready next.writable
    have ssa := (ensure_ready b.raw ok ready).2.2.1
    have names := (ensured_types b.raw).1
    constructor
    · change ∃ bits, bits < 61 ∧ (ensure b.raw).ssa.keys.size = 2^bits
      rw [ssa]
      exact dest.range
    · change 3 ≤ (ensure b.raw).ssa.keys.count vacant
      rw [ssa]
      exact dest.spare
    · change (ensure b.raw).var_types[_]? = _
      rw [names]
      exact dest.declared

theorem packet_destination (a : Request) (flags : HeaderWords) (val : UInt64 → Value) (x y : UInt64)
    (reg : Var) (dest : Destination a.builder reg) (ready : Ready a.builder.raw)
    (ok : Writable a.builder.raw) : Destination (beforePacket a flags val x y) reg := by
  have before : Destination (relayed a flags.kind x y val).2.2 reg := by
    unfold relayed
    split
    · exact walk_destination _ val _ _ _ _ reg dest ready ok
    · exact dest
  unfold beforePacket
  generalize (relayed a flags.kind x y val).2.2 = b at before ⊢
  unfold locatedBuilder
  split
  · rw [set_location]
    split
    · exact ⟨before.range,before.spare,before.declared⟩
    · exact before
  · exact before

structure Remaining (b : Builder) (reg : Var) : Prop where
  table : ReadyTable b.ssa
  idle : b.ssa.call_kind.size = 0
  stack : b.ssa.results.size < 2^64
  declared : b.var_types[(w reg.id).toNat]? = some scalar64

theorem after_read (b : SessionBuilder) (reg : Var) (good : Remaining b.raw reg)
    (ready : Ready b.raw) (ok : Writable b.raw) : Remaining (afterUse b).raw reg := by
  have ssa := (ensure_ready b.raw ok ready).2.2.1
  have names := (ensured_types b.raw).1
  constructor
  · change ReadyTable (cleared (ensure b.raw).ssa)
    rw [ssa]
    have shape := good.table.shape
    refine ⟨⟨shape.aligned,shape.power,shape.spare⟩,?_,good.table.growth⟩
    intro p valid live
    have found : find (cleared b.raw.ssa) (slotKey b.raw.ssa p) = find b.raw.ssa (slotKey b.raw.ssa p) :=
      seek_keys (s := cleared b.raw.ssa) (t := b.raw.ssa) rfl _ _ _ _
    exact found.trans (good.table.indexed p valid live)
  · change (ensure b.raw).ssa.call_kind.size = 0
    rw [ssa,good.idle]
  · change (ensure b.raw).ssa.results.size < 2^64
    rw [ssa]
    exact good.stack
  · change (ensure b.raw).var_types[_]? = _
    rw [names]
    exact good.declared

theorem result_unique {α : Type} {run : Nat → α} {fuel : Nat → Option α} {x y : α}
    (first : Stable run fuel x) (second : Stable run fuel y) : x = y := by
  obtain ⟨q,a⟩ := first
  obtain ⟨r,b⟩ := second
  exact (a (q+r) (by omega)).1.symm.trans (b (q+r) (by omega)).1

theorem declared_next (b : SessionBuilder) (x : Value) (out : Ssa) (reg : Var)
    (typed : b.raw.var_types[(w reg.id).toNat]? = some scalar64) :
    (writeTemp b x out).raw.var_types[(w reg.id).toNat]? = some scalar64 := by
  have bound := Array.getElem?_eq_some_iff.mp typed
  simp only [writeTemp,Temporaries.recorded,Temporaries.declared,Array.getElem?_push,typed,
    Nat.ne_of_lt bound.choose,ite_false]

theorem result_remaining (seed : TableSeeds) (b : SessionBuilder) (reg : Var)
    (dest : Destination b reg) (free : Space b) (ready : Ready b.raw) (position : b.raw.position ≠ invalid)
    (small : b.raw.f.vals.size < 2^64) (x y : Value) (left : Live b.raw x.id) (right : Live b.raw y.id)
    (fst snd : Var) (mid result : SessionBuilder)
    (first : Stable (tempAt seed b x) (fun n => «temp$fuel» n b x) (fst,mid))
    (second : Stable (tempAt seed mid y) (fun n => «temp$fuel» n mid y) (snd,result)) :
    Remaining result.raw reg := by
  have room := free.room
  obtain ⟨t,saved,one⟩ := temp_stored seed b x ready small position free.slots.ready (by omega) left
  have same := congrArg Prod.snd (result_unique first one)
  change mid = writeTemp b x t at same
  subst mid
  let m := writeTemp b x t
  have slots := two_remaining b reg dest free.slots saved
  have len : m.raw.var_types.size = b.raw.var_types.size+1 := Array.size_push _
  obtain ⟨out,added,two⟩ := temp_stored seed m y ready small position slots.ready
    (by rw [len]; exact room) ⟨right.valid,right.type⟩
  have same := congrArg Prod.snd (result_unique second two)
  change result = writeTemp m y out at same
  subst result
  obtain ⟨calls,stack⟩ := saved_stacks saved
  obtain ⟨lastCalls,lastStack⟩ := saved_stacks added
  change out.call_kind = t.call_kind at lastCalls
  change out.results = t.results at lastStack
  exact ⟨defined_again slots added,
    show out.call_kind.size = 0 by rw [lastCalls,calls,free.idle],
    show out.results.size < 2^64 by rw [lastStack,stack]; exact free.stack,
    declared_next m y out reg (declared_next b x t reg dest.declared)⟩

theorem prepared_inputs (s : Seeds) (b : SessionBuilder) (free : Space b) (reg : Var)
    (dest : Destination b reg) (env : UInt32 → UInt64) {n : Nat}
    (room : Available (state b env) (n+1)) (x y : Value) {l r : UInt64}
    (left : SSAWord (state b env) x.id l) (right : SSAWord (state b env) y.id r) (opt : Bool) :
    ∃ last, Inputs s b last x y opt ∧ Remaining last.raw reg := by
  have cap := available_step room
  have small : b.raw.f.vals.size < 2^64 := by
    have v : b.raw.f.vals.size < invalid.toNat := cap.vals
    have := invalid.toNat_lt
    omega
  have lx : Live b.raw x.id := ⟨left.valid,by rw [show «Func::value_type» b.raw.f x.id = scalar64 from left.ty]; decide⟩
  have ly : Live b.raw y.id := ⟨right.valid,by rw [show «Func::value_type» b.raw.f y.id = scalar64 from right.ty]; decide⟩
  obtain ⟨fst,snd,mid,result,_,_,_,pos,ctx,f,midCtx,a,e,lhs,rhs⟩ :=
    local_declarations s.tables b cap.ready cap.writable free.idle free.stack small free.slots free.room x y lx ly
  have preserved : KeptWords b result :=
    ⟨by rw [f]; exact Kept.self _,pos,by rw [f],by rw [f],lhs.ready,lhs.writable,ctx⟩
  have first := kept_after result lhs.ready lhs.writable
  have second := kept_after (afterUse result) first.ready first.writable
  have good := result_remaining s.tables b reg dest free cap.ready cap.writable.position small x y lx ly
    fst snd mid result a e
  have after := after_read result reg good lhs.ready lhs.writable
  exact ⟨_,⟨preserved.trans (first.trans second),fst,snd,mid,result,afterUse result,midCtx,ctx,ctx,ctx,a,e,
    operand_word s result fst x lhs opt,
    operand_word s (afterUse result) snd y (still_local result _ _ rhs) opt⟩,
    after_read _ reg after first.ready first.writable⟩

theorem emitted_names (b : Builder) (d : InstData) (args : I) (ty : UInt32) :
    (oneAnswer (builtArgs b d args ty)).2.var_types = b.var_types :=
  (ensured_types (withArgs b args)).1

theorem generated_write (b : Builder) (reg : Var) (last : SessionBuilder) (out : UInt32 × Builder)
    (d : InstData) (args : I) (ty : UInt32) (ok : Remaining b reg)
    (cap : b.f.vals.size < invalid.toNat) (saved : Generated b d args ty out)
    (names : out.2.var_types = b.var_types) (kind : ty = scalar64) :
    WriteSpace (combine last out).2 reg (combine last out).1 := by
  have small : out.2.f.vals.size < 2^64 := by
    rw [saved.values,Array.size_push]
    have := invalid.toNat_lt
    omega
  have current := saved.preserves
  refine ⟨current.ready,current.writable,small,?_,?_,?_,⟨saved.valid,?_⟩,?_⟩
  · change ReadyTable out.2.ssa
    rw [current.ssa]
    exact ok.table
  · change out.2.ssa.call_kind.size = 0
    rw [current.ssa,ok.idle]
  · change out.2.ssa.results.size < 2^64
    rw [current.ssa]
    exact ok.stack
  · change «Func::value_type» out.2.f out.1 ≠ invalid
    rw [saved.kind,kind]
    decide
  · change out.2.var_types[(w reg.id).toNat]? = some («Func::value_type» out.2.f out.1)
    rw [names,saved.kind,kind,ok.declared]

def PlanWrites (s : Seeds) (b : SessionBuilder) (reg : Var)
    (code arg : UInt64) (x y : Value) (opt : Bool) :=
  ∃ out : Value × SessionBuilder,
    Stable (fun n => planAt s n b (n32 code) arg wordKind opt x y)
      (fun n => «planned$fuel» n b (n32 code) arg wordKind opt x y) out ∧
    WriteSpace out.2 reg out.1

theorem word_ready (s : Seeds) (b : SessionBuilder) (free : Space b) (reg : Var)
    (dest : Destination b reg) (env : UInt32 → UInt64) (room : Available (state b env) 1)
    (op : WordOp) (x y : Value) (l r : UInt64) (left : SSAWord (state b env) x.id l)
    (right : SSAWord (state b env) y.id r) (opt : Bool) :
    PlanWrites s b reg binaryPlan.toUInt64 (request op) x y opt := by
  obtain ⟨last,inputs,remaining⟩ := prepared_inputs s b free reg dest env room x y left right opt
  have cap := available_step (kept_room inputs.kept env room)
  have lhs := kept_value inputs.kept env left
  have rhs := kept_value inputs.kept env right
  have code : op.source ≠ 0 ∧ ¬op.source > lastBinary := by cases op <;> decide
  obtain ⟨done,saved,_⟩ := binary_stored last.raw op.source x.id y.id cap code lhs.valid rhs.valid s.emit
  exact ⟨_,planned_binary s op b last x y opt inputs _ done,
    generated_write last.raw reg last _ _ _ _ remaining cap.vals saved
      (emitted_names last.raw _ _ _) lhs.ty⟩

theorem guard_ready (s : Seeds) (b : SessionBuilder) (free : Space b) (reg : Var)
    (dest : Destination b reg) (env : UInt32 → UInt64) (room : Available (state b env) 2)
    (op : GuardOp) (x y : Value) (l r : UInt64) (left : SSAWord (state b env) x.id l)
    (right : SSAWord (state b env) y.id r) (opt : Bool) :
    PlanWrites s b reg comparePlan.toUInt64 op.tag x y opt := by
  obtain ⟨last,inputs,remaining⟩ := prepared_inputs s b free reg dest env room x y left right opt
  have cap := kept_room inputs.kept env room
  have lhs := kept_value inputs.kept env left
  have rhs := kept_value inputs.kept env right
  have code : ¬op.code > cc_ule := by cases op <;> decide
  obtain ⟨compare,saved⟩ := compare_exact last.raw (available_step cap) _ x.id y.id code lhs.valid rhs.valid s.emit
  let cmp := oneAnswer (compareOutput last.raw op.code x.id y.id)
  let mid : MachineState := ⟨cmp.2,env⟩
  have valid := available_step (available_next (t := mid) (id := cmp.1) cap saved)
  have single : Room cmp.2 1 :=
    ⟨valid.ready,valid.writable,valid.inside,valid.insts,valid.vals,
      by have := valid.args; change cmp.2.f.args.size+2 < 2^32 at this; omega,valid.results⟩
  obtain ⟨extend,wide⟩ :=
    conversion_exact s.emit cmp.2 extendUnsigned scalar64 cmp.1 single (by decide) saved.valid
  let result := convertAnswer cmp.2 extendUnsigned scalar64 cmp.1
  have unchanged : cmp.2.var_types = last.raw.var_types := emitted_names last.raw _ _ _
  have spare : Remaining cmp.2 reg := by
    have kept : cmp.2.ssa = last.raw.ssa := saved.preserves.ssa
    exact ⟨by rw [kept]; exact remaining.table,by rw [kept,remaining.idle],
      by rw [kept]; exact remaining.stack,by rw [unchanged,remaining.declared]⟩
  exact ⟨_,planned_compare s op b last x y opt inputs cmp result compare extend,
    generated_write cmp.2 reg last result _ _ _ spare single.vals wide
      (emitted_names cmp.2 _ _ _) rfl⟩

def destinationState (body : Body) := (body.registers,body.values.size,body.fhomes,body.placed)

theorem walk_state (src : UInt64 → UInt64) (val : UInt64 → Value)
    (n : Nat) (i : UInt64) (body : Body) (b : SessionBuilder) :
    destinationState (walk src val n i body b).2.1 = destinationState body := by
  induction n generalizing i body b with
  | zero => rfl
  | succ n ih =>
    rw [walk,ih]
    simp only [destinationState,withRead,Array.size_setIfInBounds]

theorem receiver_state (ops : U) (n : Nat) (i : UInt64) (body : Body) :
    destinationState (receivers ops n i body) = destinationState body := by
  induction n generalizing i body with
  | zero => rfl
  | succ n ih =>
    rw [receivers,ih]
    simp only [receiveOne]
    split
    · rfl
    · simp only [destinationState,Array.size_setIfInBounds]

def publicationBody (a : Request) (flags : HeaderWords) (val : UInt64 → Value) (x y : UInt64) :=
  let out := relayed a flags.kind x y val
  markDrop (locatedBody out.2.1 flags.loc) flags.kind flags.dest

theorem publication_state (a : Request) (flags : HeaderWords) (val : UInt64 → Value) (x y : UInt64) :
    destinationState (publicationBody a flags val x y) = destinationState a.body := by
  have mark : ∀ (body : Body), destinationState (markDrop (locatedBody body flags.loc) flags.kind flags.dest) =
      destinationState body := by
    intro body
    unfold markDrop locatedBody
    split <;> split <;> rfl
  unfold publicationBody
  rw [mark]
  unfold relayed
  rw [projected_pair,receiver_state]
  split
  · apply walk_state
  · rfl

structure PlacementReady (a : Request) : Prop where
  fits : FitsLookup a.body
  allowed : permitted a.body (instructionDest a)
  valid : (instructionDest a).toNat < a.body.values.size
  target : Destination a.builder (var_at a.body.registers (instructionDest a))

theorem placed_write (p : Publication) (a : Request) (flags : HeaderWords) (val : UInt64 → Value)
    (x y : UInt64) (ready : PlacementReady a) (b : SessionBuilder) (v : Value)
    (writes : WriteSpace b (var_at a.body.registers (instructionDest a)) v) :
    ∃ out, Delivered p (publicationBody a flags val x y) b (instructionDest a) v out := by
  have shape := publication_state a flags val x y
  generalize publicationBody a flags val x y = body at shape ⊢
  simp only [destinationState,Prod.mk.injEq] at shape
  obtain ⟨regs,size,homes,placed⟩ := shape
  apply ordinary_write
  · exact ⟨by unfold homeRows; rw [homes]; exact ready.fits.fields,
      by rw [placed]; exact ready.fits.placed⟩
  · unfold permitted homeFor homeRows placement
    rw [homes,placed]
    exact ready.allowed
  · rw [size]
    exact ready.valid
  · rw [regs]
    exact writes

theorem dispatch_write (t : Transport) (i : Index) (p : Place) (a : Request)
    (s : Seeds) (val : UInt64 → Value) (key : UInt32) (j k code arg : UInt64)
    (ok : RowInputs i p a key j k) (live : LiveInputs a val j k)
    (selected : «Ops::word_request» p.ops key true = some (code,arg))
    (pos : Positioned i p key)
    (move : Transferred t.copy p.ops p.plan p.later (operandPlace p j k).words
      p.fi p.bi p.ii key code arg)
    (v : Value) (b : SessionBuilder)
    (resolved : Stable (resolvedAt t i p a (plannedFlags a) s) (resolvedFuel i p a (plannedFlags a))
      (v,b,past (operandPlace p j k) code arg))
    (writes : PlanWrites s (beforePacket a (plannedFlags a) val j k)
      (var_at a.body.registers (instructionDest a)) code arg
      (actualValue a val j) (actualValue a val k) a.body.optimize) :
    WriteSpace b (var_at a.body.registers (instructionDest a)) v := by
  let before := (operandPlace p j k).words
  have fits : before.size+3 < 2^64 := by
    simp only [before,operandPlace,Array.size_append]
    change p.words.size+3+3 < 2^64
    exact ok.space
  obtain ⟨out,run,ready⟩ := writes
  have step := packet_stable s _ (packet before p.after code arg wordKind) code arg wordKind
    a.body.optimize (actualValue a val j) (actualValue a val k)
    (header_exact before p.after _ _ _ fits) out run
  unfold received at step
  rw [cursor_after _ _ _ _ _ fits] at step
  have same := result_unique resolved (resolved_dispatch t i p a (plannedFlags a) s val key j k code arg ok
    (planned_read a val j k live) selected pos move _ step)
  have ev : v = out.1 := congrArg Prod.fst same
  have eb : b = commitRaw (beforePacket a (plannedFlags a) val j k) out.2 := congrArg (fun r => r.2.1) same
  rw [ev,eb]
  exact ⟨ready.ready,ready.writable,ready.small,ready.table,ready.idle,ready.stack,ready.live,ready.decl⟩

structure PublishedInstruction (t : Transport) (i : Index) (p : Place) (a : Request)
    (pub : Publication) (val : UInt64 → Value) (key : UInt32) (j k code arg : UInt64)
    (v : Value) (b : SessionBuilder) (out : Ssa) : Prop where
  trace : InstructionTrace t i p a key wordKind j k code arg
  operands :
    let flags := plannedFlags a
    let read := relayed a flags.kind j k val
    «Body::operand_values» read.2.1 read.2.2 flags.kind flags.dest flags.loc 2 #[j,k] =
      ((actualValue a val j,actualValue a val k,⟨invalid⟩),publicationBody a flags val j k,
        beforePacket a flags val j k)
  resolved :
    let pre := instructionPlace p a wordKind
    Stable (resolvedAt t i pre a (plannedFlags a) pub.seeds) (resolvedFuel i pre a (plannedFlags a))
      (v,b,past (operandPlace pre j k) code arg)
  valid : is_invalid v = false
  delivered : Delivered pub (publicationBody a (plannedFlags a) val j k) b (instructionDest a) v out
  published :
    let h := (rawHeader p a wordKind j k code arg).1
    let body := publicationBody a (instructionFlags h) val j k
    Publishes pub body b h.dest h.post h.replayed v (true,cacheResult body h.dest v,updateLocal b out)

theorem complete_write (t : Transport) (i : Index) (p : Place) (a : Request)
    (pub : Publication) (val : UInt64 → Value) (key : UInt32) (j k code arg : UInt64)
    (ok : RowInputs i p a key j k) (pos : Positioned i p key)
    (live : LiveInputs a val j k) (room : p.words.size + 10 < 2^64)
    (selected : «Ops::word_request» p.ops key true = some (code,arg))
    (move : Transferred t.copy p.ops p.plan p.later
      (operandPlace (instructionPlace p a wordKind) j k).words p.fi p.bi p.ii key code arg)
    (trace : InstructionTrace t i p a key wordKind j k code arg)
    (v : Value) (b : SessionBuilder) (valid : is_invalid v = false)
    (resolved :
      let pre := instructionPlace p a wordKind
      Stable (resolvedAt t i pre a (plannedFlags a) pub.seeds) (resolvedFuel i pre a (plannedFlags a))
        (v,b,past (operandPlace pre j k) code arg))
    (ready : PlacementReady a)
    (writes : PlanWrites pub.seeds (beforePacket a (plannedFlags a) val j k)
      (var_at a.body.registers (instructionDest a)) code arg
      (actualValue a val j) (actualValue a val k) a.body.optimize) :
    ∃ out, PublishedInstruction t i p a pub val key j k code arg v b out := by
  have write := dispatch_write t i (instructionPlace p a wordKind) a pub.seeds val key j k code arg
    (header_inputs i p a wordKind _ _ _ ok room) live selected (header_position i p a wordKind key pos)
    move v b resolved writes
  obtain ⟨out,done⟩ := placed_write pub a (plannedFlags a) val j k ready b v write
  have reads := packet_inputs t a (plannedFlags a) val j k (planned_read a val j k live)
  refine ⟨out,trace,reads.2.1,resolved,valid,done,?_⟩
  rw [planned_header p a wordKind j k code arg (by omega)]
  exact done.written

def cachedOutput (a : Request) (val : UInt64 → Value) (j k : UInt64) (v : Value)
    (b : SessionBuilder) (out : Ssa) : Value × SessionBuilder :=
  let body := publicationBody a (plannedFlags a) val j k
  let dest := instructionDest a
  («Body::value» (cacheResult body dest v) dest,updateLocal b out)

theorem published_word (t : Transport) (i : Index) (p : Place) (a : Request)
    (pub : Publication) (val : UInt64 → Value) (j k : UInt64)
    (wrapping : Bool) (op : WordOp) (symbols : Unshadowed p.ops wrapping op)
    (ok : RowInputs i p a (spelling p.ops wrapping op) j k)
    (pos : Positioned i p (spelling p.ops wrapping op))
    (dest : instructionDest a ≠ absentOffset) (room : p.words.size + 10 < 2^64)
    (live : LiveInputs a val j k) (ready : PlacementReady a) (env : UInt32 → UInt64) (l r : UInt64)
    (initial : Space a.builder) (capacity : Available (state a.builder env) 1)
    (lhs : SSAWord (state a.builder env) (actualValue a val j).id l)
    (rhs : SSAWord (state a.builder env) (actualValue a val k).id r) :
    ∃ v b out, PublishedInstruction t i p a pub val (spelling p.ops wrapping op) j k
      binaryPlan.toUInt64 (request op) v b out ∧
      observeWord env (unpack (cachedOutput a val j k v b out)) = WordOp.value l r op := by
  obtain ⟨trace,answer⟩ := instruction_word t i p a wordKind pub.seeds val j k wrapping op symbols
    ok pos dest room live env l r initial capacity lhs rhs
  rw [trace.flags] at answer
  obtain ⟨result,resolved,valid,_,_,value⟩ := answer
  have saved := packet_preserves a (plannedFlags a) val j k initial capacity.ready capacity.writable
  have target := packet_destination a (plannedFlags a) val j k _ ready.target capacity.ready capacity.writable
  have plan := word_ready pub.seeds _ saved.2 _ target env (kept_room saved.1 env capacity) op _ _ l r
    (kept_value saved.1 env lhs) (kept_value saved.1 env rhs) a.body.optimize
  have move := transfer_word t.copy p.ops wrapping op symbols p.plan p.later
    (operandPlace (instructionPlace p a wordKind) j k).words p.fi p.bi p.ii pos.fits
  obtain ⟨out,done⟩ := complete_write t i p a pub val _ j k _ _ ok pos live room
    (producer_word p.ops wrapping op symbols) move trace result.1 result.2 valid resolved ready plan
  refine ⟨result.1,result.2,out,done,?_⟩
  simp only [cachedOutput,done.delivered.cached]
  exact value

theorem published_guard (t : Transport) (i : Index) (p : Place) (a : Request)
    (pub : Publication) (val : UInt64 → Value) (j k : UInt64)
    (op : GuardOp) (symbols : GuardSymbol p.ops op)
    (ok : RowInputs i p a (guardKey p.ops op) j k)
    (pos : Positioned i p (guardKey p.ops op))
    (dest : instructionDest a ≠ absentOffset) (room : p.words.size + 10 < 2^64)
    (live : LiveInputs a val j k) (ready : PlacementReady a) (env : UInt32 → UInt64) (l r : UInt64)
    (initial : Space a.builder) (capacity : Available (state a.builder env) 2)
    (lhs : SSAWord (state a.builder env) (actualValue a val j).id l)
    (rhs : SSAWord (state a.builder env) (actualValue a val k).id r) :
    ∃ last cmp ext out,
      PublishedInstruction t i p a pub val (guardKey p.ops op) j k comparePlan.toUInt64 op.tag
        (combine last ext).1 (combine last ext).2 out ∧
      Generated last.raw (compareData last.raw op.code (actualValue a val j).id)
        #[(actualValue a val j).id,(actualValue a val k).id]
        (truthy («Builder::ty_of» last.raw (actualValue a val j).id)) cmp ∧
      Generated cmp.2 (row convertCat extendUnsigned scalar64) #[cmp.1] scalar64 ext ∧
      readComparison env cmp (cachedOutput a val j k (combine last ext).1 (combine last ext).2 out) =
        some (asWord (GuardOp.test l r op)) := by
  obtain ⟨trace,answer⟩ := instruction_guard t i p a wordKind pub.seeds val j k op symbols
    ok pos dest room live env l r initial capacity lhs rhs
  rw [trace.flags] at answer
  obtain ⟨last,cmp,ext,_,test,wide,resolved,valid,_,_,value⟩ := answer
  have saved := packet_preserves a (plannedFlags a) val j k initial capacity.ready capacity.writable
  have target := packet_destination a (plannedFlags a) val j k _ ready.target capacity.ready capacity.writable
  have plan := guard_ready pub.seeds _ saved.2 _ target env (kept_room saved.1 env capacity) op _ _ l r
    (kept_value saved.1 env lhs) (kept_value saved.1 env rhs) a.body.optimize
  have move := transfer_guard t.copy p.ops op symbols p.plan p.later
    (operandPlace (instructionPlace p a wordKind) j k).words p.fi p.bi p.ii pos.fits
  obtain ⟨out,done⟩ := complete_write t i p a pub val _ j k _ _ ok pos live room
    (producer_guard p.ops op symbols) move trace _ _ valid resolved ready plan
  refine ⟨last,cmp,ext,out,done,test,wide,?_⟩
  simp only [cachedOutput,done.delivered.cached]
  exact value

end Resumption.Vesper.Scalar
