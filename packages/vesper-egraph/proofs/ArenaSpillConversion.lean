namespace Resumption.Vesper.Session
open Transfer ResumeEquations Scalar

abbrev signedWideKind : UInt64 := 11

def keepBuilder (b : SessionBuilder) (out : Binding) : Binding :=
  (out.1,commitRaw b out.2)

-- The generated blocks take one extra step to reach the direct scalar
-- coercion than either the extension or the reduction path.
noncomputable def spillConversion (k : Nat) (b : SessionBuilder) (v : Value) (kind : UInt64)
    (opt : Bool) : Option Binding := do
  if kind == wordKind then return (v,b)
  let lane := (value_type b v).1.code
  let b := commitRaw b (value_type b v).2
  if is_wide_kind kind then
    if lane == scalar64 then
      if kind == signedWideKind then
        return keepBuilder b (← «ins_sextend$fuel» (m := Option) (k+1) b ty_i128 v)
      else
        return keepBuilder b (← «ins_uextend$fuel» (m := Option) (k+1) b ty_i128 v)
    else return (v,b)
  if lane == ty_i128.code then
    let low ← «ins_ireduce$fuel» (m := Option) (k+1) b ty_i64 v
    let next := commitRaw b low.2
    return keepBuilder next (← «coerce$fuel» (m := Option) (k+1) next low.1 kind opt)
  return keepBuilder b (← «coerce$fuel» (m := Option) k b v kind opt)

theorem spill_conversion (k : Nat) (b : SessionBuilder) (v : Value) (kind : UInt64) (opt : Bool) :
    «body_coerce$fuel» (m := Option) (k+8) b v kind opt =
      spillConversion k b v kind opt := by
  simp only [ty_i128,«$block_ty_i128_0»,Id.run,show ∀ t : Ty, (pure t : Id Ty) = t from fun _ => rfl,
    keepBuilder,commitRaw,spillConversion,wordKind,scalar64,signedWideKind,«body_coerce$fuel»,
    «$block_body_coerce_0$fuel»,«$block_body_coerce_1$fuel»,«$block_body_coerce_2$fuel»,
    «$block_body_coerce_3$fuel»,«$block_body_coerce_5$fuel»,«$block_body_coerce_6$fuel»,
    «$block_body_coerce_7$fuel»,«$block_body_coerce_8$fuel»,«$block_body_coerce_9$fuel»,
    «$block_body_coerce_10$fuel»,«$block_body_coerce_11$fuel»,«$block_body_coerce_12$fuel»,
    «$block_body_coerce_13$fuel»,«$block_body_coerce_16$fuel»,«$block_body_coerce_17$fuel»,
    «$block_body_coerce_18$fuel»]

open Temporaries

-- Read the local through its declared variable and the current SSA entry.
-- The conversion contract concerns only the value-producing instructions.
structure ConvertedSpill (body : Body) (key : UInt64) (cleared : SessionBuilder)
    (ptr x : Value) (out : Binding) : Prop where
  live : InRange out.1.id out.2.raw.f.vals.size
  pointer : «Func::value_type» out.2.raw.f ptr.id ≠ invalid
  space : Capacity out.2.raw ptr.id storeOperands
  table : ReadyTable out.2.raw.ssa
  names : out.2.raw.var_types.size < invalid.toNat
  converted : ∃ bound, ∀ k ≥ bound,
    spillConversion k cleared x (at64 body.kinds key) body.optimize = some out

theorem spill_local_value (s : ParkSeeds) (seed : Scalar.Seeds) (body : Body)
    (b : SessionBuilder) (ty : Ty) (key : UInt64) (x : Value) (n : Nat)
    (valid : key.toNat < body.addresses.size)
    (source : LocalName b.raw (var_at body.locals key).id x.id) :
    let ready := commitRaw b (afterUse b)
    let plan := planSlot ready x
    let words := spillWords ready x
    Capacity plan.2.2.raw x.id (n+words*clearCost+1) →
    ∃ (ptr : Value) (cleared : SessionBuilder), Capacity cleared.raw ptr.id n ∧ InRange x.id cleared.raw.f.vals.size ∧
      ∀ out, ConvertedSpill body key cleared ptr x out →
      ∃ state : SessionBuilder, ∃ address : Var, address.id ≠ invalid ∧
        (spillAddress body key address).addresses[key.toNat]? = some address.id ∧
        ∃ bound, ∀ k ≥ bound, «Body::spill$fuel» (m := Option) k body b ty key =
          some ((),spillAddress body key address,state) := by
  intro ready plan words space
  obtain ⟨start,read⟩ := use_local seed.resolver b (var_at body.locals key) x source
  obtain ⟨result,_,room,live,q,clear⟩ := spill_cleared s seed body b ty key x (afterUse b) n space
  let ptr := (combine plan.2.2 result).1
  let cleared := zeroStores ptr words 0 (combine plan.2.2 result).2
  refine ⟨ptr,cleared,room,live,?_⟩
  intro out ok
  obtain ⟨p,convert⟩ := ok.converted
  obtain ⟨saved,_,r,publish⟩ := spill_published s seed.tables body cleared ptr x out.1 key out.2 valid
    ok.space ok.live ok.pointer ok.table ok.names
  let state := (written (commitRaw cleared out.2) ptr out.1 0 plainFlags).2
  let bound := max (max p q) (max r start)
  have done (j : Nat) (hj : j ≥ bound) :=
    publish (j+8) (by unfold bound at hj; omega)
      (by rw [spill_conversion]; exact convert j (by unfold bound at hj; omega))
  obtain ⟨_,stored,fresh⟩ := done bound (Nat.le_refl _)
  refine ⟨writeTemp state ptr saved,⟨nextVar state.raw⟩,fresh,stored,
    spillBudget (bound+8) ready x + 4,?_⟩
  intro k hk
  obtain ⟨j,hj,rfl⟩ : ∃ j ≥ bound, k = spillBudget (j+8) ready x + 4 := by
    unfold spillBudget at *
    exact ⟨k - (8 + 3 + clearDepth (spillWords ready x) + 4),by omega,by omega⟩
  have enough : start ≤ spillBudget (j+8) ready x + 2 := by
    unfold spillBudget
    unfold bound at hj
    omega
  have level : spillBudget (j+8) ready x = (j+3+clearDepth (spillWords ready x))+8 := by
    unfold spillBudget; omega
  rw [clear (j+8) (by unfold bound at hj; omega) (read _ enough).2,level]
  exact (done _ (by omega)).1

end Resumption.Vesper.Session
