namespace Vesper.ModalCorrespondence
open TableEquations
noncomputable section

abbrev GraphQuery := UInt32 → UInt32 → UInt32 → UInt64
abbrev ScopeResume := UInt64 → UInt64 → UInt64 → UInt32 → Array ListRef → UInt32 →
  (UInt32 → UInt32 → Bool) → Array UInt32 → Array GenericNode → UInt32 → UInt64

def scopeSteps : Nat → ScopeResume → ScopeResume
  | 0, k => k
  | n + 1, k =>
    let next := scopeSteps n k
    «open_$block_scoped_facts_5»
      («open_$block_scoped_facts_6» «open_$block_scoped_facts_8»
        («open_$block_scoped_facts_9» («open_$block_scoped_facts_10»
          («open_$block_scoped_facts_12» next))))
      «open_$block_scoped_facts_7»

variable (lists : Array ListRef) (pool : Array UInt32) (missing : UInt32)
  (rows : Array GenericNode) (graph : GraphQuery) (occurs : UInt32 → UInt32 → Bool)
  (t params : UInt32)

def scopeMatch (start count : Nat) :=
  (List.range' start count).any fun i =>
    occurs t (generic_name rows lists pool missing params i.toUInt64)

def scopeBack : Nat := 5
def scopeExit : Nat := 2
def scopeCost (n : Nat) := scopeBack * n + scopeExit

theorem scope_loop (k : ScopeResume) (extra : Nat) (bits : UInt64)
    (i bound : UInt64) (n : Nat) (range : i.toNat + n = bound.toNat) :
    let answer := if scopeMatch lists pool missing rows occurs t params i.toNat n then
      bits ||| layout.external else bits
    scopeSteps (n + 1) k i bound bits params lists missing occurs pool rows t = answer ∧
    «$block_scoped_facts_5$fuel» (m := Option) (extra + scopeCost n)
      i bound bits params lists missing occurs pool rows t = some answer := by
  induction n generalizing i with
  | zero =>
    have eq : i = bound := UInt64.toNat_inj.mp range
    subst i
    simp [scopeSteps, scopeMatch, scopeCost, scopeExit, Id.run, pure, «open_$block_scoped_facts_5»,
      «$block_scoped_facts_5$fuel», «open_$block_scoped_facts_7», «$block_scoped_facts_7$fuel»]
  | succ n ih =>
    have lt : i < bound := UInt64.lt_iff_toNat_lt.mpr (by omega)
    have next := cursor_step i bound lt
    have tail := ih (i + 1) (by omega)
    have cost : extra + scopeCost (n + 1) = extra + scopeCost n + scopeBack := by
      unfold scopeCost; rw [Nat.mul_add, Nat.mul_one]; omega
    have lookup : scopeMatch lists pool missing rows occurs t params i.toNat (n + 1) =
        (occurs t (generic_name rows lists pool missing params i) ||
          scopeMatch lists pool missing rows occurs t params (i + 1).toNat n) := by
      simp [scopeMatch, List.range'_succ, next]
    rw [lookup, cost, scopeSteps, scopeBack]
    by_cases found : occurs t (generic_name rows lists pool missing params i) = true <;>
      simp [-UInt64.toNat_add, Id.run, pure, lt, found, apply_mentions,
        «open_$block_scoped_facts_5», «$block_scoped_facts_5$fuel», «open_$block_scoped_facts_6»,
          «$block_scoped_facts_6$fuel», «open_$block_scoped_facts_8», «$block_scoped_facts_8$fuel»,
          «open_$block_scoped_facts_9», «$block_scoped_facts_9$fuel», «open_$block_scoped_facts_10»,
          «$block_scoped_facts_10$fuel», «open_$block_scoped_facts_12», «$block_scoped_facts_12$fuel»,
          tail.1, tail.2] <;> rfl

def scopeExec (k : ScopeResume) :=
  let count := (list_len lists params).toNat
  «open_scoped_facts» («open_$block_scoped_facts_0» «open_$block_scoped_facts_1»
    («open_$block_scoped_facts_2» («open_$block_scoped_facts_3» (scopeSteps (count + 1) k))))
    lists pool missing rows graph occurs t params

def scopeValue :=
  let count := list_len lists params
  if count == 0 then graph t missing missing
  else
    let bits := graph t params missing
    if scopeMatch lists pool missing rows occurs t params 0 count.toNat then
      bits ||| layout.external else bits

def scopeEntry : Nat := 4

theorem scope_exact (k : ScopeResume) (extra : Nat) :
    let count := list_len lists params
    let answer := scopeValue lists pool missing rows graph occurs t params
    scopeExec lists pool missing rows graph occurs t params k = answer ∧
    «scoped_facts$fuel» (m := Option) (extra + scopeCost count.toNat + scopeEntry)
      lists pool missing rows graph occurs t params = some answer := by
  let count := list_len lists params
  have loop := scope_loop lists pool missing rows occurs t params k extra
    (graph t params missing) 0 count count.toNat (by simp)
  simp only [UInt64.toNat_zero] at loop
  by_cases empty : list_len lists params = 0 <;>
    simp [scopeValue, scopeExec, empty, scopeEntry, «scoped_facts$fuel», «open_scoped_facts»,
      «open_$block_scoped_facts_0», «$block_scoped_facts_0$fuel», «open_$block_scoped_facts_1»,
        «$block_scoped_facts_1$fuel», «open_$block_scoped_facts_2», «$block_scoped_facts_2$fuel»,
        «open_$block_scoped_facts_3», «$block_scoped_facts_3$fuel», apply_facts, facts, Id.run, pure]
  exact loop

def limitedMask := modeWord "linear" ||| modeWord "affine"

variable (types : Array TypeNode) (capsule : UInt32) (base : UInt32 → UInt32)
  (marks : UInt32 → UInt64) (query : UInt32 → UInt32 → UInt64)

def typedResult :=
  let name := type_name types missing (base t)
  let bits := query t params ||| (marks t &&& limitedMask)
  let value := { absentField missing with ty := t, name := name, bits := bits }
  if name != missing && name == capsule then
    let inner := list_at lists pool missing (receiver_type types (base t)).b 0
    { value with payload := type_name types missing (base inner), payload_bits := query inner params }
  else value

theorem scoped_type_exact :
    scoped_type lists pool missing types capsule base marks query t params =
      typedResult lists pool missing t params types capsule base marks query := by
  by_cases hit : type_name types missing (base t) = missing <;>
    by_cases same : type_name types missing (base t) = capsule <;>
      simp [scoped_type, typedResult, apply_symbol, apply_scoped, apply_bits,
        plain, Id.run, pure, absentField, hit, same] <;> constructor <;> rfl

def queriedType (k : ScopeResume) :=
  typed lists pool missing types capsule base marks
    (fun ty generics => scopeExec lists pool missing rows graph occurs ty generics k) t

theorem typed_exact (k : ScopeResume) :
    queriedType lists pool missing rows graph occurs t types capsule base marks k =
      typedResult lists pool missing t missing types capsule base marks
        (scopeValue lists pool missing rows graph occurs) := by
  have same (ty generics : UInt32) :=
    (scope_exact lists pool missing rows graph occurs ty generics k 0).1
  unfold queriedType
  rw [funext (fun ty => funext (same ty))]
  exact scoped_type_exact lists pool missing t missing types capsule base marks _

theorem typed_facts (k : ScopeResume) (empty : list_len lists missing = 0) :
    let v := queriedType lists pool missing rows graph occurs t types capsule base marks k
    v.ty = t ∧ v.name = type_name types missing (base t) ∧
      v.bits = graph t missing missing ||| (marks t &&& limitedMask) := by
  dsimp only
  rw [typed_exact]
  unfold typedResult
  dsimp only
  split <;> simp [scopeValue, empty]

theorem field_bits (k : ScopeResume) (empty : list_len lists missing = 0) :
    (initialField (fun i => queriedType lists pool missing rows graph occurs i types capsule base marks k)
      marks t).bits = graph t missing missing ||| marks t := by
  simp only [initialField, (typed_facts lists pool missing rows graph occurs t
    types capsule base marks k empty).2.2]
  apply UInt64.eq_of_toBitVec_eq
  apply BitVec.eq_of_getLsbD_eq
  intro i _
  simp only [UInt64.toBitVec_or, UInt64.toBitVec_and, BitVec.getLsbD_or, BitVec.getLsbD_and]
  cases (marks t).toBitVec.getLsbD i <;> simp

theorem graph_projection (q : QueryTables) (adts : Array AdtNode)
    (variants : Array VariantNode) (fields : Array FieldNode) (owner : Value)
    (key : UInt32) (cut : ValueFieldResume) (k : ValueVariantResume)
    (rest : ValueAdtResume) (scope : ScopeResume) (project : ProjectionResume)
    (binder : BinderResume) (fits : adts.size < 2 ^ 64)
    (empty : list_len q.lists q.missing = 0) (axis : Axis)
    (root : UInt32) (layers : List Mark)
    (found : fieldDeclaration adts variants fields q.lists q.pool q.missing owner.name key 0 adts.size = t)
    (present : t ≠ q.missing) (wrapped : Peels q.arena t root layers)
    (required : has (graph t q.missing q.missing ||| annotations layers) (restriction axis) = true) :
    ∃ d, ∀ extra (b : BaseResume) (a : MarkResume),
      let peel := baseRun q (d + extra) b
      let decode := markRun q (d + extra) a
      let make := fun i => queriedType q.lists q.pool q.missing rows graph occurs i
        q.types capsule peel decode scope
      let read := fun o f => fieldValueExec adts variants fields q.lists q.pool q.missing o f
        make decode cut k rest
      has (projectionExec q.missing rows q.types q.lists q.pool peel occurs make
        (facts graph q.missing) owner read (fun o => binderExec adts q.missing o binder)
        key project).bits (restriction axis) = true := by
  obtain ⟨d, agree⟩ := (query_exact q t root (annotations layers)).mpr ⟨layers, wrapped, rfl⟩
  refine ⟨d, ?_⟩
  intro extra b a peel decode make read
  apply projection_restriction
  have init := field_initialization adts variants fields q.lists q.pool q.missing owner.name key
    make decode cut k rest 0 fits
  dsimp only at init
  rw [found] at init
  unfold read
  rw [init.resolve_right (fun miss => present miss.1)]
  unfold make
  rw [field_bits q.lists q.pool q.missing rows graph occurs t q.types capsule peel decode scope empty]
  unfold decode
  rw [(Prod.mk.inj (agree extra b a).2).1]
  exact required

end
end Vesper.ModalCorrespondence
