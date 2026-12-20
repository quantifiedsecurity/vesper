namespace Resumption.Vesper.Temporaries
open ResumeEquations Transfer

def nextVar (b : Builder) := n32 b.var_types.size.toUInt64

def declared (b : Builder) (ty : UInt32) := { b with var_types := b.var_types.push ty }

theorem declaration (b : Builder) (ty : UInt32) (ready : Ready b)
    (room : b.var_types.size < invalid.toNat) :
    «Builder::declare_var» b ty = (nextVar b,declared b ty) ∧
    (nextVar b).toNat = b.var_types.size ∧ nextVar b ≠ invalid ∧
    (declared b ty).var_types[(w (nextVar b)).toNat]? = some ty := by
  have fresh : (nextVar b).toNat = b.var_types.size := narrow _ (Nat.lt_trans room invalid.toNat_lt)
  refine ⟨?_,fresh,?_,?_⟩
  · simp only [«Builder::declare_var»,«$block_Builder::declare_var_0»,no_error b ready]
    rfl
  · intro h
    rw [h] at fresh
    omega
  · simp only [widen,fresh,declared,Array.getElem?_push_size]

def defineVar (seed : TableSeeds) (n : Nat) := openW (defineAt seed n)

theorem assign (seed : TableSeeds) (b : Builder) (ready : Ready b) (small : b.f.vals.size < 2^64)
    (position : b.position ≠ invalid) (var x ty : UInt32) (live : InRange x b.f.vals.size)
    (existsTy : b.var_types[(w var).toNat]? = some ty) (valid : ty ≠ invalid)
    (ok : «Func::value_type» b.f x = ty) (out : Ssa) (stored : Defined b.ssa out var b.position x)
    (write : Stable (fun k => defineAt seed k b.ssa var x b.position)
      (fun k => «Ssa::def_var$fuel» k b.ssa var x b.position) ((),out)) :
    Stable (fun k => defineVar seed k b var x)
      (fun k => «Builder::def_var$fuel» k b var x) ((),{ b with ssa := out }) := by
  obtain ⟨q,run⟩ := write
  refine ⟨q+12,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+12 := ⟨k-12,by omega⟩
  have arg := accepted_value b x small live
  have get : «Option::unwrap_or» (some ty) (4294967295 : UInt32) = ty := rfl
  have matchTy : (ty != ty) = false := by simp
  have active : (ty == 4294967295) = false := beq_eq_false_iff_ne.mpr valid
  have here : (b.position == 4294967295) = false := beq_eq_false_iff_ne.mpr position
  constructor
  · simp only [defineVar,openW,no_error b ready,arg,existsTy,get,active,ok,matchTy,here,
      (run (m+12) (by omega)).1,stored.frame]
    rfl
  · simp only [«Builder::def_var$fuel»,«$block_Builder::def_var_0$fuel»,«$block_Builder::def_var_2$fuel»,
      «$block_Builder::def_var_3$fuel»,«$block_Builder::def_var_5$fuel»,«$block_Builder::def_var_6$fuel»,
      «$block_Builder::def_var_9$fuel»,«$block_Builder::def_var_10$fuel»,«$block_Builder::def_var_13$fuel»,
      «$block_Builder::def_var_14$fuel»,«$block_Builder::def_var_17$fuel»,«$block_Builder::def_var_18$fuel»,
      no_error b ready,arg,existsTy,get,active,ok,matchTy,here,(run m (by omega)).2,stored.frame,
      Option.bind_eq_bind,Option.bind_some]
    rfl

theorem undeclared (seed : TableSeeds) (b : Builder) (ready : Ready b) (small : b.f.vals.size < 2^64)
    (var x : UInt32) (live : InRange x b.f.vals.size) (absent : b.var_types[(w var).toNat]? = none) :
    Stable (fun k => defineVar seed k b var x) (fun k => «Builder::def_var$fuel» k b var x)
      ((),(«Builder::fail» b "variable is used but its type has not been declared").2) := by
  refine ⟨7,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+7 := ⟨k-7,by omega⟩
  simp only [defineVar,openW,«Builder::def_var$fuel»,«$block_Builder::def_var_0$fuel»,
    «$block_Builder::def_var_2$fuel»,«$block_Builder::def_var_3$fuel»,«$block_Builder::def_var_5$fuel»,
    «$block_Builder::def_var_6$fuel»,«$block_Builder::def_var_8$fuel»,no_error b ready,
    accepted_value b x small live,absent,fail_frame]
  exact ⟨rfl,rfl⟩

def temporary (seed : TableSeeds) (b : Builder) (x : UInt32) (k : Nat) :=
  let (v,t) := «Builder::declare_var» b («Func::value_type» b.f x)
  (v,(defineVar seed k t v x).2)

noncomputable def temporaryFuel (b : Builder) (x : UInt32) (k : Nat) : Option (UInt32 × Builder) :=
  let (v,t) := «Builder::declare_var» b («Func::value_type» b.f x)
  («Builder::def_var$fuel» (m := Option) k t v x).map fun out => (v,out.2)

def recorded (b : Builder) (x : UInt32) (out : Ssa) :=
  { declared b («Func::value_type» b.f x) with ssa := out }

structure Live (b : Builder) (x : UInt32) : Prop where
  valid : InRange x b.f.vals.size
  type : «Func::value_type» b.f x ≠ invalid

theorem bind_operand (seed : TableSeeds) (b : Builder) (ready : Ready b)
    (small : b.f.vals.size < 2^64) (position : b.position ≠ invalid)
    (table : ReadyTable b.ssa) (room : b.var_types.size < invalid.toNat)
    (x : UInt32) (live : Live b x) :
    ∃ out, Defined b.ssa out (nextVar b) b.position x ∧
      Stable (temporary seed b x) (temporaryFuel b x) (nextVar b,recorded b x out) := by
  let ty := «Func::value_type» b.f x
  obtain ⟨decl,_,_,type⟩ := declaration b ty ready room
  obtain ⟨out,stored,write⟩ := define_read seed b.ssa table (nextVar b) x b.position position
  obtain ⟨q,run⟩ := assign seed (declared b ty) ready small position (nextVar b) x ty live.valid type
    live.type rfl out stored write
  refine ⟨out,stored,q,?_⟩
  intro k h
  obtain ⟨step,proof⟩ := run k h
  unfold ty at decl step proof
  simp only [temporary,temporaryFuel,decl,step,proof,Option.map_some]
  exact ⟨rfl,rfl⟩

def twoOperands (seed : TableSeeds) (read : ReadLoop) (b : Builder) (x y : UInt32) (k : Nat) :=
  let (fst,left) := temporary seed b x k
  let (snd,right) := temporary seed left y k
  let get := openG (readAt read k)
  (fst,snd,get right.ssa fst right.position,get right.ssa snd right.position,right)

noncomputable def operandsFuel (b : Builder) (x y : UInt32) (k : Nat) :
    Option (UInt32 × UInt32 × UInt32 × UInt32 × Builder) := do
  let (fst,left) ← temporaryFuel b x k
  let (snd,right) ← temporaryFuel left y k
  let lhs ← «Ssa::get_def$fuel» k right.ssa fst right.position
  let rhs ← «Ssa::get_def$fuel» k right.ssa snd right.position
  pure (fst,snd,lhs,rhs,right)

theorem temporary_pair (seed : TableSeeds) (read : ReadLoop) (b : Builder) (ready : Ready b)
    (small : b.f.vals.size < 2^64) (position : b.position ≠ invalid)
    (table : TwoSlots b.ssa) (room : b.var_types.size+1 < invalid.toNat)
    (x y : UInt32) (left : Live b x) (right : Live b y) :
    ∃ first second out, first.toNat = b.var_types.size ∧ second.toNat = b.var_types.size+1 ∧
      first ≠ second ∧ out.f = b.f ∧ out.position = b.position ∧
      Stable (twoOperands seed read b x y) (operandsFuel b x y) (first,second,x,y,out) := by
  obtain ⟨t,saved,q,assignL⟩ := bind_operand seed b ready small position table.ready (by omega) x left
  let mid := recorded b x t
  have len : mid.var_types.size = b.var_types.size+1 := Array.size_push _
  have cap : mid.var_types.size < invalid.toNat := by rw [len]; exact room
  obtain ⟨out,added,p,assignR⟩ := bind_operand seed mid ready small position
    (defined_again table saved) cap y ⟨right.valid,right.type⟩
  have first := (declaration b («Func::value_type» b.f x) ready (by omega)).2.1
  have second := (declaration mid («Func::value_type» mid.f y) ready cap).2.1
  rw [len] at second
  have diff : nextVar b ≠ nextVar mid := by intro eq; rw [eq] at first; omega
  have live : valueAt t (key (nextVar b) b.position) ≠ invalid := by rw [saved.read]; exact left.valid.1
  have firstRead := (added.keeps (nextVar b) b.position (.inl diff) live).trans saved.read
  have secondRead : valueAt out (key (nextVar mid) b.position) = y := added.read
  obtain ⟨u,getL⟩ := lookup_exact read out (nextVar b) b.position
  obtain ⟨v,getR⟩ := lookup_exact read out (nextVar mid) b.position
  unfold valueAt at firstRead secondRead
  rw [firstRead] at getL
  rw [secondRead] at getR
  refine ⟨nextVar b,nextVar mid,recorded mid y out,first,second,diff,rfl,rfl,max q (max p (max u v)),?_⟩
  intro k h
  obtain ⟨a,c⟩ := assignL k (by omega)
  obtain ⟨e,f⟩ := assignR k (by omega)
  obtain ⟨l,m⟩ := getL k (by omega)
  obtain ⟨r,n⟩ := getR k (by omega)
  change temporary seed b x k = (nextVar b,mid) at a
  change temporaryFuel b x k = some (nextVar b,mid) at c
  simp only [twoOperands,operandsFuel,a,c,e,f,Option.bind_eq_bind,Option.bind_some]
  change (_,_,openG _ out _ b.position,openG _ out _ b.position,_) = _ ∧
    Option.bind («Ssa::get_def$fuel» k out (nextVar b) b.position) _ = _
  dsimp only at l m r n
  rw [l,r,m]
  simp only [Option.bind_some]
  change _ ∧ Option.bind («Ssa::get_def$fuel» k out (nextVar mid) b.position) _ = _
  rw [n]
  exact ⟨trivial,rfl⟩

end Resumption.Vesper.Temporaries

namespace Resumption.Vesper.Temporaries
open ResumeEquations Transfer

def tempAt (seed : TableSeeds) (b : SessionBuilder) (x : Value) (k : Nat) :=
  openk (openj (defineVar seed k)) b x

theorem operand_type (b : SessionBuilder) (x : Value) (ready : Ready b.raw)
    (small : b.raw.f.vals.size < 2^64) (live : Live b.raw x.id) :
    value_type b x = (⟨«Func::value_type» b.raw.f x.id⟩,b) := by
  have same : «Builder::value_type» b.raw x.id = («Func::value_type» b.raw.f x.id,b.raw) := by
    simp only [«Builder::value_type»,«$block_Builder::value_type_0»,«$block_Builder::value_type_2»,
      no_error _ ready,accepted_value _ _ small live.valid]
    rfl
  simp only [value_type,«$block_value_type_0»,same]
  rfl

def writeTemp (b : SessionBuilder) (x : Value) (out : Ssa) :=
  { b with raw := recorded b.raw x.id out }

theorem temp_stored (seed : TableSeeds) (b : SessionBuilder) (x : Value) (ready : Ready b.raw)
    (small : b.raw.f.vals.size < 2^64) (position : b.raw.position ≠ invalid)
    (table : ReadyTable b.raw.ssa) (room : b.raw.var_types.size < invalid.toNat)
    (live : Live b.raw x.id) :
    ∃ out, Defined b.raw.ssa out (nextVar b.raw) b.raw.position x.id ∧
      Stable (tempAt seed b x) (fun k => «temp$fuel» k b x)
        (⟨nextVar b.raw⟩,writeTemp b x out) := by
  let ty := «Func::value_type» b.raw.f x.id
  obtain ⟨decl,_,_,type⟩ := declaration b.raw ty ready room
  obtain ⟨out,stored,write⟩ := define_read seed b.raw.ssa table (nextVar b.raw) x.id b.raw.position position
  obtain ⟨q,run⟩ := assign seed (declared b.raw ty) ready small position (nextVar b.raw) x.id ty live.valid type
    live.type rfl out stored write
  have value := operand_type b x ready small live
  have name : declare_var b ⟨ty⟩ = (⟨nextVar b.raw⟩,{ b with raw := declared b.raw ty }) := by
    simp only [declare_var,«$block_declare_var_0»,decl]
    rfl
  change value_type b x = (⟨ty⟩,b) at value
  refine ⟨out,stored,q+2,?_⟩
  intro k h
  obtain ⟨m,rfl⟩ : ∃ m, k = m+2 := ⟨k-2,by omega⟩
  constructor
  · simp only [tempAt,openk,openj,value,name,(run (m+2) (by omega)).1]
    rfl
  · simp only [«temp$fuel»,«def_var$fuel»,value,name,(run m (by omega)).2,
      Option.bind_eq_bind,Option.bind_some]
    rfl

def readPair (seed : TableSeeds) (reader : ReadLoop) (b : SessionBuilder) (x y : Value) (k : Nat) :=
  let (fst,left) := tempAt seed b x k
  let (snd,right) := tempAt seed left y k
  let get := openG (readAt reader k)
  (fst,snd,get right.raw.ssa fst.id right.raw.position,get right.raw.ssa snd.id right.raw.position,right)

noncomputable def readPairFuel (b : SessionBuilder) (x y : Value) (k : Nat) :
    Option (Var × Var × UInt32 × UInt32 × SessionBuilder) := do
  let (fst,left) ← «temp$fuel» k b x
  let (snd,right) ← «temp$fuel» k left y
  let lhs ← «Ssa::get_def$fuel» k right.raw.ssa fst.id right.raw.position
  let rhs ← «Ssa::get_def$fuel» k right.raw.ssa snd.id right.raw.position
  pure (fst,snd,lhs,rhs,right)

theorem api_pair (seed : TableSeeds) (read : ReadLoop) (b : SessionBuilder) (ready : Ready b.raw)
    (small : b.raw.f.vals.size < 2^64) (position : b.raw.position ≠ invalid)
    (table : TwoSlots b.raw.ssa) (room : b.raw.var_types.size+1 < invalid.toNat)
    (x y : Value) (left : Live b.raw x.id) (right : Live b.raw y.id) :
    ∃ first second out, first.id.toNat = b.raw.var_types.size ∧ second.id.toNat = b.raw.var_types.size+1 ∧
      first.id ≠ second.id ∧ out.raw.f = b.raw.f ∧ out.raw.position = b.raw.position ∧ out.helpers = b.helpers ∧
      Stable (readPair seed read b x y) (readPairFuel b x y) (first,second,x.id,y.id,out) := by
  obtain ⟨t,saved,q,assignL⟩ := temp_stored seed b x ready small position table.ready (by omega) left
  let mid := writeTemp b x t
  have len : mid.raw.var_types.size = b.raw.var_types.size+1 := Array.size_push _
  have cap : mid.raw.var_types.size < invalid.toNat := by rw [len]; exact room
  obtain ⟨out,added,p,assignR⟩ := temp_stored seed mid y ready small position
    (defined_again table saved) cap ⟨right.valid,right.type⟩
  have first := (declaration b.raw («Func::value_type» b.raw.f x.id) ready (by omega)).2.1
  have second := (declaration mid.raw («Func::value_type» mid.raw.f y.id) ready cap).2.1
  rw [len] at second
  have diff : nextVar b.raw ≠ nextVar mid.raw := by intro eq; rw [eq] at first; omega
  have live : valueAt t (key (nextVar b.raw) b.raw.position) ≠ invalid := by rw [saved.read]; exact left.valid.1
  have firstRead := (added.keeps (nextVar b.raw) b.raw.position (.inl diff) live).trans saved.read
  have secondRead : valueAt out (key (nextVar mid.raw) b.raw.position) = y.id := added.read
  obtain ⟨u,getL⟩ := lookup_exact read out (nextVar b.raw) b.raw.position
  obtain ⟨v,getR⟩ := lookup_exact read out (nextVar mid.raw) b.raw.position
  unfold valueAt at firstRead secondRead
  rw [firstRead] at getL
  rw [secondRead] at getR
  refine ⟨⟨nextVar b.raw⟩,⟨nextVar mid.raw⟩,writeTemp mid y out,first,second,diff,rfl,rfl,rfl,
    max q (max p (max u v)),?_⟩
  intro k h
  obtain ⟨a,c⟩ := assignL k (by omega)
  obtain ⟨e,f⟩ := assignR k (by omega)
  obtain ⟨l,m⟩ := getL k (by omega)
  obtain ⟨r,n⟩ := getR k (by omega)
  change tempAt seed b x k = (⟨nextVar b.raw⟩,mid) at a
  change «temp$fuel» k b x = some (⟨nextVar b.raw⟩,mid) at c
  simp only [readPair,readPairFuel,a,c,e,f,Option.bind_eq_bind,Option.bind_some]
  change (_,_,openG _ out _ b.raw.position,openG _ out _ b.raw.position,_) = _ ∧
    Option.bind («Ssa::get_def$fuel» k out (nextVar b.raw) b.raw.position) _ = _
  dsimp only at l m r n
  rw [l,r,m]
  simp only [Option.bind_some]
  change _ ∧ Option.bind («Ssa::get_def$fuel» k out (nextVar mid.raw) b.raw.position) _ = _
  rw [n]
  exact ⟨trivial,rfl⟩

end Resumption.Vesper.Temporaries
