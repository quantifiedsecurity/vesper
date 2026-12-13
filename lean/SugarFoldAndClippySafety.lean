/-! A pure fragment of the Chapter 7 sum sugar and Chapter 19 folding model.
Expressions use natural arithmetic and an explicit environment. The lookup
model receives the lexical catalog after parsing. -/
namespace Vesper.SugarFoldAndClippySafety

inductive Term where
  | literal (value : Nat)
  | read (name : Nat)
  | add (left right : Term)

noncomputable def eval (env : Nat → Nat) : Term → Nat
  | .literal n => n
  | .read name => env name
  | .add left right => eval env left + eval env right

def expandSum (terms : List Term) : Term := terms.foldr Term.add (.literal 0)

noncomputable def foldSum : Term → Option (List Term)
  | .literal 0 => some []
  | .add term rest => (foldSum rest).map (term :: ·)
  | _ => none

theorem fold_expanded_sum (terms : List Term) : foldSum (expandSum terms) = some terms := by
  induction terms with
  | nil => rfl
  | cons term rest ih =>
      change (foldSum (expandSum rest)).map (term :: ·) = some (term :: rest)
      rw [ih]
      rfl

private theorem foldSum_sound (term : Term) (terms : List Term)
    (matched : foldSum term = some terms) : expandSum terms = term := by
  induction term generalizing terms with
  | literal n =>
      cases n with
      | zero =>
          change some [] = some terms at matched
          cases matched
          rfl
      | succ n =>
          change none = some terms at matched
          contradiction
  | read name =>
      change none = some terms at matched
      contradiction
  | add left right _ ih =>
      change (foldSum right).map (left :: ·) = some terms at matched
      cases h : foldSum right with
      | none => simp [h] at matched
      | some rest =>
          simp [h] at matched
          subst terms
          change Term.add left (expandSum rest) = Term.add left right
          rw [ih rest h]

theorem sugar_fold_roundtrip_preserves_eval (env : Nat → Nat) (term : Term)
    (terms : List Term) (matched : foldSum term = some terms) :
    eval env (expandSum terms) = eval env term := by
  rw [foldSum_sound term terms matched]

structure SugarRule where
  package : Nat
  spelling : Nat

def eligible (localPackage spelling : Nat) (direct : List Nat)
    (imported : List (Nat × Nat)) (rule : SugarRule) : Bool :=
  (rule.spelling == spelling) &&
    ((rule.package == localPackage) ||
      (direct.contains rule.package && imported.contains (rule.package, spelling)))

def selectSugar (localPackage spelling : Nat) (direct : List Nat)
    (imported : List (Nat × Nat)) (rules : List SugarRule) : Option SugarRule :=
  rules.find? (eligible localPackage spelling direct imported)

theorem transitive_sugar_never_selected (localPackage spelling : Nat) (direct : List Nat)
    (imported : List (Nat × Nat)) (rules : List SugarRule) (rule : SugarRule)
    (external : rule.package ≠ localPackage) (transitive : rule.package ∉ direct) :
    selectSugar localPackage spelling direct imported rules ≠ some rule := by
  intro selected
  have allowed := List.find?_some selected
  simp [eligible, external, transitive] at allowed

theorem sum_model_accepts_reads_and_nested_additions :
    let terms := [Term.read 3, .add (.literal 2) (.literal 4)]
    foldSum (expandSum terms) = some terms ∧ eval id (expandSum terms) = 9 := by
  exact ⟨fold_expanded_sum _, rfl⟩

theorem unrelated_addition_is_not_folded :
    foldSum (.add (.read 3) (.literal 4)) = none := rfl

theorem lookup_skips_transitive_and_unimported_rules :
    let rules : List SugarRule := [⟨3, 9⟩, ⟨2, 9⟩, ⟨4, 9⟩]
    selectSugar 1 9 [2, 4] [(3, 9), (4, 9)] rules = some ⟨4, 9⟩ := rfl

abbrev SymId := Nat

def synthUse (env : SymId → Option SymId) (kw targetDef : SymId) : SymId → Option SymId :=
  fun x => if x = kw then some targetDef else env x

theorem import_synth_preserves_existing_resolution
    (env : SymId → Option SymId)
    (kw targetDef : SymId)
    (h_fresh : env kw = none) :
    synthUse env kw targetDef kw = some targetDef ∧
    ∀ x defId, env x = some defId → synthUse env kw targetDef x = some defId := by
  refine ⟨by simp [synthUse], ?_⟩
  intro x defId h_bound
  have h_ne : x ≠ kw := by
    intro h_eq
    subst h_eq
    rw [h_fresh] at h_bound
    cases h_bound
  simp [synthUse, h_ne, h_bound]

end Vesper.SugarFoldAndClippySafety

-- §19.7. Model the evidence required to publish a fold. The checker supplies
-- canonical helper identities, lexical provenance and the ordered typed trace.
-- This model does not certify the parser or the production trace extractor.
noncomputable section
namespace Vesper.SugarFoldSafety

abbrev SymId := Nat
abbrev Cost := Nat

inductive PassMode where
  | sharedIn | exclInout | writeOut | consumeSink

inductive VisibilityTier where
  | lexScope | directDep | currentPkg | stdPrelude | transitiveExcluded

def VisibilityTier.rank : VisibilityTier → Nat
  | .lexScope => 4
  | .directDep => 3
  | .currentPkg => 2
  | .stdPrelude => 1
  | .transitiveExcluded => 0

def VisibilityTier.admissible (t : VisibilityTier) : Prop := 0 < t.rank

-- A normalized node records the resolved definition and ordered operands.
-- Branches and sequencing are distinct operators. Repeated occurrences of a
-- hole look up the same capture, including its evaluation position.
inductive Core where
  | atom (id : SymId)
  | node (op : SymId) (left right : Core)

inductive Template where
  | hole (slot : Nat)
  | atom (id : SymId)
  | node (op : SymId) (left right : Template)

def enforest (args : Nat → Core) : Template → Core
  | .hole i => args i
  | .atom id => .atom id
  | .node op l r => .node op (enforest args l) (enforest args r)

inductive Matches (args : Nat → Core) : Template → Core → Prop where
  | hole (i : Nat) : Matches args (.hole i) (args i)
  | atom (id : SymId) : Matches args (.atom id) (.atom id)
  | node {op : SymId} {l r : Template} {a b : Core} :
      Matches args l a → Matches args r b →
      Matches args (.node op l r) (.node op a b)

theorem inversion_roundtrip {args : Nat → Core} {rhs : Template} {src : Core}
    (matched : Matches args rhs src) : enforest args rhs = src := by
  induction matched with
  | hole => rfl
  | atom => rfl
  | node _ _ left right =>
    unfold enforest
    rw [left, right]

structure Loan where
  mode : PassMode
  root : SymId
  fields : List SymId

structure SugarRule where
  kw : SymId
  tier : VisibilityTier
  rhs : Template
  loans : List Loan
  emitsEffs : List SymId
  foldedCost : Cost

structure Site where
  expr : Core
  loans : List Loan
  effects : List SymId
  cost : Cost
  rootScope : Prop
  temporaryEscapes : Prop

structure Admitted (rule : SugarRule) (args : Nat → Core) (site : Site) : Prop where
  visible : rule.tier.admissible
  authored : site.rootScope
  closed : ¬ site.temporaryEscapes
  matched : Matches args rule.rhs site.expr
  modes : rule.loans = site.loans
  effects : ∀ e ∈ rule.emitsEffs, e ∈ site.effects
  cheaper : rule.foldedCost < site.cost

-- The observation may include the entire effect, evaluation and drop trace.
theorem sugar_fold_roundtrip_preserves_eval {Val : Type} (eval : Core → Val)
    {rule : SugarRule} {args : Nat → Core} {site : Site}
    (h : Admitted rule args site) :
    eval (enforest args rule.rhs) = eval site.expr ∧
    rule.loans = site.loans ∧ (∀ e ∈ rule.emitsEffs, e ∈ site.effects) ∧
    rule.foldedCost < site.cost :=
  ⟨congrArg eval (inversion_roundtrip h.matched), h.modes, h.effects, h.cheaper⟩

-- All contenders cover the same span, so minimizing replacement cost
-- maximizes savings. A winner must strictly beat every other contender.
def Beats (x y : SugarRule) : Prop :=
  y.tier.rank < x.tier.rank ∨
    (y.tier.rank = x.tier.rank ∧ x.foldedCost < y.foldedCost)

def Eligible (graph : List SugarRule) (s : Site) (r : SugarRule) : Prop :=
  r ∈ graph ∧ ∃ args, Admitted r args s

structure Selected (graph : List SugarRule) (s : Site) (winner : SugarRule) : Prop where
  eligible : Eligible graph s winner
  best : ∀ other, Eligible graph s other → winner = other ∨ Beats winner other

theorem transitive_sugar_never_selected {g : List SugarRule} {s : Site}
    {r : SugarRule} (excluded : r.tier = .transitiveExcluded) : ¬ Selected g s r := by
  intro h
  obtain ⟨_, fold⟩ := h.eligible.2
  have visible := fold.visible
  rw [excluded] at visible
  exact Nat.lt_irrefl 0 visible

theorem selected_unique_and_cheaper {g : List SugarRule} {s : Site} {x y : SugarRule}
    (hx : Selected g s x) (hy : Selected g s y) :
    x = y ∧ x.foldedCost < s.cost := by
  obtain ⟨_, fold⟩ := hx.eligible.2
  refine ⟨?_, fold.cheaper⟩
  rcases hx.best y hy.eligible with eq | xy
  · exact eq
  rcases hy.best x hx.eligible with eq | yx
  · exact eq.symm
  rcases xy with higher | ⟨rank, cheaper⟩
  · rcases yx with lower | ⟨same, _⟩
    · exact (Nat.lt_asymm higher lower).elim
    · exact (Nat.ne_of_lt higher same.symm).elim
  · rcases yx with higher | ⟨_, dearer⟩
    · exact (Nat.ne_of_lt higher rank.symm).elim
    · exact (Nat.lt_asymm cheaper dearer).elim

theorem equal_savings_tie_blocks_fix {g : List SugarRule} {s : Site} {x y : SugarRule}
    (other : Eligible g s y) (distinct : x ≠ y)
    (rank : y.tier.rank = x.tier.rank) (cost : x.foldedCost = y.foldedCost) :
    ¬ Selected g s x := by
  intro winner
  rcases winner.best y other with eq | higher | ⟨_, cheaper⟩
  · exact distinct eq
  · exact Nat.ne_of_lt higher rank
  · exact Nat.ne_of_lt cheaper cost

end Vesper.SugarFoldSafety
