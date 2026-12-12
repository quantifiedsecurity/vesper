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
