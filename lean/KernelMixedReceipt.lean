import KernelMixedRules
import KernelLRAT

namespace Vesper.Kernel.Mixed
open CertificateTheory

private def maxTerms := 64
private def maxColumns := 64
private def maxRows := 512
private def maxEdges := 512
private def maxLiterals := 4096

-- Derive the three fresh arrangement atoms in production order. A fresh atom
-- contributes no assumption; the only added clauses must have CheckedRule
-- evidence. Original atom definitions always win at their own indices.
private def extraAtoms (q : Query) : Array Atom := Id.run do
  let mut out := #[]
  let mut seen : List (Nat × Nat) := []
  if !q.derived || q.nodes.size > maxTerms || q.atoms.size > maxRows || q.columns > maxColumns then return out
  for i in [:q.nodes.size] do
    for j in [:i] do
      let some a := q.nodes[i]? | continue
      let some b := q.nodes[j]? | continue
      if a.symbol != b.symbol || a.children.length != b.children.length then continue
      for (u,v) in (i,j) :: a.children.zip b.children do
        let pair := (min u v, max u v)
        if pair.1 == pair.2 || seen.contains pair then continue
        let some (some x) := q.termColumns[pair.1]? | continue
        let some (some y) := q.termColumns[pair.2]? | continue
        seen := pair :: seen
        out := ((out.push (.eq pair.1 pair.2)).push (.le (difference x y))).push (.le (difference y x))
  return out

private def extended (q : Query) (extra : Array Atom) : CertificateTheory.Query :=
  { theory q with atom := fun i =>
      if i < q.atoms.size then (theory q).atom i else extra[i-q.atoms.size]?.getD .prop }

private def extendModel (m : Model (theory q)) (extra : Array Atom) : Model (extended q extra) :=
  ⟨m.val, m.fnValue, m.point, m.bits, m.interpret, m.shared⟩

private theorem assignment_prefix (m : Model (theory q)) (extra : Array Atom) (h : i < q.atoms.size) :
    assignment (extendModel m extra) i = assignment m i := by
  simp only [assignment, extended, h, ite_true, extendModel]
  cases (theory q).atom i <;> rfl

private def wellFormed (q : Query) : Bool :=
  q.termColumns.size == q.nodes.size &&
  q.nodes.toList.zipIdx.all (fun (n,i) => n.children.all (· < i)) &&
  q.termColumns.all (fun col => col.all (· < q.columns)) &&
  q.atoms.all (fun a => (atomKind a.kind).isSome && a.coefficients.length == q.columns &&
    match atomKind a.kind with
    | some .equality => a.left < q.nodes.size && a.right < q.nodes.size
    | _ => true)

private def holdsWire (a : Nat → Bool) (c : List Nat) :=
  ∃ w ∈ c, a (w / 2 - 1) != (w % 2 == 1)

/-- No model of the externally supplied ground declarations satisfies all
original clauses, including the empty-clause case. -/
def Valid (q : Query) : Prop := ∀ m : Model (theory q), ¬ ∀ c ∈ q.clauses, holdsWire (assignment m) c

private structure Prepared (q : Query) where
  extra : Array Atom
  rules : List (Addition (extended q extra))
  proof : ByteArray

private def prepare (q : Query) (b : ByteArray) : Option (Prepared q) := do
  guard (wellFormed q)
  let extra := extraAtoms q
  guard (!q.derived || (extra.size != 0 && q.atoms.size + extra.size ≤ maxRows &&
    (q.nodes.toList.map (·.children.length)).sum ≤ maxEdges && (q.clauses.map List.length).sum ≤ maxLiterals))
  let eq := extended q extra
  let e ← decodeEvidence b (q.atoms.size + extra.size)
  let inScope := fun w => 2 ≤ w && w / 2 ≤ q.atoms.size + extra.size
  guard (e.equalities.all fun l => l.left.all (· < q.nodes.size) && l.right.all (· < q.nodes.size) &&
    l.clause.all fun w => inScope w && (eq.atom (unpack w).1 matches .eq ..))
  guard (e.integers.all fun l => l.clause.all fun w => inScope w && (eq.atom (unpack w).1 matches .le ..))
  let links ← e.links.mapM (linkRules eq)
  let lemmas ← orderedRules eq e
  return ⟨extra, links.flatten ++ lemmas, e.proof⟩

private def additions (r : Prepared q) : List (List Nat) := r.rules.map fun a => a.clause.map pack

def check (q : Query) (b : ByteArray) : Bool :=
  q.clauses.all (fun c => c.all fun w => 2 ≤ w && w / 2 ≤ q.atoms.size) &&
  match prepare q b with
  | none => false
  | some r => LRAT.acceptsClauses (q.clauses ++ additions r) r.proof

theorem check_sound {q b} (h : check q b = true) : Valid q := by
  unfold check at h
  cases hr : prepare q b with
  | none => simp [hr] at h
  | some r =>
    simp only [hr, Bool.and_eq_true, List.all_eq_true, decide_eq_true_eq] at h
    intro m sat
    let m' := extendModel m r.extra
    apply LRAT.acceptsClauses_sound h.2 (fun i => assignment m' (i-1))
    intro c hc
    rcases List.mem_append.mp hc with orig | theoryClause
    · obtain ⟨w, hw, val⟩ := sat c orig
      have hv := h.1 _ orig _ hw
      exact ⟨w, hw, by simpa only [m', assignment_prefix m r.extra (show w/2-1 < q.atoms.size by omega)] using val⟩
    · obtain ⟨a, _, rfl⟩ := List.mem_map.mp theoryClause
      obtain ⟨⟨i,pol⟩, present, yes⟩ := checkedRule_sound a.justified m'
      refine ⟨pack (i,pol), List.mem_map.mpr ⟨_,present,rfl⟩, ?_⟩
      cases pol <;> simp_all [pack, show (2 * (i + 1) + 1) / 2 - 1 = i by omega]

end Vesper.Kernel.Mixed
