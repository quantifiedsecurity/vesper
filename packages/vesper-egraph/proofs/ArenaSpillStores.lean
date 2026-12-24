namespace Resumption.Vesper.Session
open Transfer ResumeEquations Scalar

-- Materialize one i64 zero, then emit a two-operand store.
abbrev clearCost : Nat := 1 + storeOperands

def zeroStore (b : SessionBuilder) (ptr : Value) (offset : UInt64) :=
  let zero := made b ty_i64 0
  (written zero.2 ptr zero.1 (Int32.ofInt (Int.ofNat offset.toNat)) plainFlags).2

theorem zero_store (s : ParkSeeds) (b : SessionBuilder) (ptr : Value) (offset : UInt64)
    (n : Nat) (space : Capacity b.raw ptr.id (n+clearCost)) :
    let out := zeroStore b ptr offset
    Capacity out.raw ptr.id n ∧ Keeps b out ∧
      Stable (fun k => clearWord (parkOps s k).lit (parkOps s k).save b ptr offset)
        (fun k => clearFuel k b ptr offset) out := by
  obtain ⟨_,q,rfl,room,keep,live,lit⟩ :=
    make_constant s b ptr (n+storeOperands) ty_i64 0 space
  obtain ⟨_,p,rfl,capacity,kept,store⟩ := write_field s (made b ty_i64 0).2 ptr n
    (made b ty_i64 0).1 (Int32.ofInt (Int.ofNat offset.toNat)) room live plainFlags
  refine ⟨capacity,fun {_} h => kept (keep h),max q p+1,?_⟩
  intro k hk
  have same : commitRaw b (made b ty_i64 0).2 = (made b ty_i64 0).2 := rfl
  dsimp only [clearWord,clearFuel]
  constructor
  · rw [(lit k (by omega)).1,same,(store k (by omega)).1]
    rfl
  · obtain ⟨j,rfl⟩ : ∃ j, k = j+1 := ⟨k-1,by omega⟩
    rw [«zero$fuel»,(lit j (by omega)).2]
    have eta : ({ raw := (made b ty_i64 0).2.raw, helpers := b.helpers } : SessionBuilder) =
        (made b ty_i64 0).2 := rfl
    simp only [Option.bind_eq_bind,Option.bind_some,pure,eta,same,(store (j+1) (by omega)).2]
    rfl

def zeroStores (ptr : Value) : Nat → UInt64 → SessionBuilder → SessionBuilder
  | 0, _, b => b
  | n+1, offset, b => zeroStores ptr n (offset+zeroStep) (zeroStore b ptr offset)

theorem zero_stores (s : ParkSeeds) (b : SessionBuilder) (ptr : Value) (offset : UInt64)
    (n spare : Nat) (space : Capacity b.raw ptr.id (spare+n*clearCost)) :
    let out := zeroStores ptr n offset b
    Capacity out.raw ptr.id spare ∧ Keeps b out ∧
      ∃ bound, ∀ k ≥ bound, clearWords k ptr n offset b = some out := by
  induction n generalizing b offset with
  | zero =>
    rw [Nat.zero_mul,Nat.add_zero] at space
    exact ⟨space,fun {_} h => h,0,fun _ _ => rfl⟩
  | succ n ih =>
    rw [Nat.succ_mul,← Nat.add_assoc] at space
    obtain ⟨next,keep,p,step⟩ := zero_store s b ptr offset (spare+n*clearCost) space
    obtain ⟨last,kept,q,rest⟩ := ih _ (offset+zeroStep) next
    refine ⟨last,fun {_} h => kept (keep h),max p q,?_⟩
    intro k hk
    dsimp only at step
    rw [clearWords,(step (k+clearDepth n) (by omega)).2,Option.bind_some]
    exact rest k (by omega)

theorem address_capacity (b : Builder) (d : InstData) (ty x : UInt32) (n : Nat)
    (out : UInt32 × Builder) (space : Capacity b x (n+1))
    (generated : Generated b d #[] ty out) :
    Capacity out.2 out.1 n ∧ InRange x out.2.f.vals.size := by
  refine ⟨⟨generated.preserves.ready,generated.preserves.writable,?_,generated.valid,?_,?_,?_,?_⟩,?_⟩
  · rw [generated.preserves.position,generated.preserves.blocks]
    exact space.inside
  · rw [generated.count]; have := space.insts; omega
  · rw [generated.args,Array.append_empty]; have := space.args; omega
  · rw [generated.values,Array.size_push]; have := space.vals; omega
  · rw [generated.results,Array.size_push]; have := space.results; omega
  · rw [generated.values,Array.size_push]
    exact ⟨space.context.1,Nat.lt_succ_of_lt space.context.2⟩

theorem spill_cleared (s : ParkSeeds) (seed : Scalar.Seeds) (body : Body) (b : SessionBuilder)
    (ty : Ty) (key : UInt64) (x : Value) (readState : SessionBuilder) (n : Nat) :
    let ready := commitRaw b readState
    let plan := planSlot ready x
    let words := spillWords ready x
    let d := addressRow ty plan.2.1 0
    Capacity plan.2.2.raw x.id (n+words*clearCost+1) →
    ∃ out, Generated plan.2.2.raw d #[] ty.code out ∧
      let addr := combine plan.2.2 out
      let cleared := zeroStores addr.1 words 0 addr.2
      Capacity cleared.raw addr.1.id n ∧ InRange x.id cleared.raw.f.vals.size ∧
      ∃ bound, ∀ k ≥ bound,
        let fuel := spillBudget k ready x
        «use_var$fuel» (m := Option) (fuel+2) b (var_at body.locals key) = some (x,readState) →
        «Body::spill$fuel» (m := Option) (fuel+4) body b ty key =
          finishSpillFuel fuel body cleared addr.1 x key := by
  intro ready plan words d space
  have room : Room plan.2.2.raw 0 := {space.space.toRoom with args := by have := space.args; omega}
  obtain ⟨out,generated,q,step⟩ := spill_address_generated seed body b ty key x readState room
  have saved := address_capacity _ _ _ _ _ _ space generated
  refine ⟨out,generated,?_⟩
  intro addr cleared
  obtain ⟨cap,kept,p,stores⟩ := zero_stores s addr.2 addr.1 0 words n saved.1
  refine ⟨cap,kept saved.2,max p q,?_⟩
  intro k hk fuel read
  rw [step k (by omega) read]
  change (clearWords (k+1) addr.1 words 0 addr.2).bind _ = _
  rw [stores (k+1) (by omega),Option.bind_some]

theorem spill_store (s : ParkSeeds) (body : Body) (b : SessionBuilder) (ptr x v : Value)
    (key : UInt64) (converted : SessionBuilder) (n : Nat) :
    let ready := commitRaw b converted
    Capacity ready.raw ptr.id (n+storeOperands) → InRange v.id ready.raw.f.vals.size →
    let state := (written ready ptr v 0 plainFlags).2
    Capacity state.raw ptr.id n ∧ Keeps ready state ∧
      ∃ bound, ∀ k ≥ bound,
        «body_coerce$fuel» (m := Option) k b x (at64 body.kinds key) body.optimize =
          some (v,converted) →
        finishSpillFuel k body b ptr x key =
          («temp$fuel» (m := Option) (k+1) state ptr).map (savePointer body key) := by
  intro ready space live state
  obtain ⟨_,q,rfl,cap,keep,run⟩ := write_field s ready ptr n v 0 space live plainFlags
  refine ⟨cap,keep,q,?_⟩
  intro k hk conversion
  exact spill_pointer k body b ptr x v key converted state conversion (run k hk).2

open Temporaries

theorem spill_published (s : ParkSeeds) (seed : TableSeeds) (body : Body)
    (b : SessionBuilder) (ptr x v : Value) (key : UInt64) (converted : SessionBuilder)
    (valid : key.toNat < body.addresses.size) :
    let ready := commitRaw b converted
    Capacity ready.raw ptr.id storeOperands → InRange v.id ready.raw.f.vals.size →
    «Func::value_type» ready.raw.f ptr.id ≠ invalid →
    ReadyTable ready.raw.ssa → ready.raw.var_types.size < invalid.toNat →
    let state := (written ready ptr v 0 plainFlags).2
    ∃ out, Defined state.raw.ssa out (nextVar state.raw) state.raw.position ptr.id ∧
      ∃ bound, ∀ k ≥ bound,
        «body_coerce$fuel» (m := Option) k b x (at64 body.kinds key) body.optimize =
          some (v,converted) →
        finishSpillFuel k body b ptr x key =
          some ((),spillAddress body key ⟨nextVar state.raw⟩,writeTemp state ptr out) ∧
        (spillAddress body key ⟨nextVar state.raw⟩).addresses[key.toNat]? = some (nextVar state.raw) ∧
        nextVar state.raw ≠ invalid := by
  intro ready space live typed table names state
  obtain ⟨cap,_,q,run⟩ := spill_store s body b ptr x v key converted 0 space live
  have room : Room ready.raw storeOperands :=
    {space.space.toRoom with args := by have := space.args; omega}
  have same : state.raw.f.vals = ready.raw.f.vals :=
    (record ready.raw (storeRow 0 plainFlags) #[v.id,ptr.id] room).unchanged
  have value : «Func::value_type» state.raw.f ptr.id = «Func::value_type» ready.raw.f ptr.id := by
    simp only [«Func::value_type»,«$block_Func::value_type_0»,«Func::val»,«$block_Func::val_0»,same]
  have ssa : state.raw.ssa = ready.raw.ssa := (store_state ready.raw v.id ptr.id 0 room plainFlags).1
  have vars : state.raw.var_types = ready.raw.var_types :=
    (ensured_types (withArgs ready.raw #[v.id,ptr.id])).1
  have small : state.raw.f.vals.size < 2^64 := by
    have bound : state.raw.f.vals.size + 0 + 1 < invalid.toNat := cap.vals
    have := invalid.toNat_lt
    omega
  obtain ⟨out,defined,p,save⟩ := spill_defined seed body state ptr key cap.ready small
    cap.writable.position (by rw [ssa]; exact table) (by rw [vars]; exact names)
    ⟨cap.context,by rw [value]; exact typed⟩ valid
  refine ⟨out,defined,max p q,?_⟩
  intro k hk conversion
  rw [run k (by omega) conversion]
  exact save k (by omega)

end Resumption.Vesper.Session
