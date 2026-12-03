import KernelObligation
import KernelLRAT
import CertificateTheory

namespace Vesper.Kernel.TheoryRefutation

open Obligation
open Vesper.CertificateTheory (Query Model assignment CheckedRule checkedRule_sound)
/-- Theory steps add clauses only when their derivations check against the
external term/atom environment. The receipt cannot introduce a new axiom.
This composition applies to refutations after theory clause reconstruction. -/
theorem flat_refutation {q : Vesper.CertificateTheory.Query}
    {input declared derived : List Clause} {lits offsets : Array UInt64} {payload : ByteArray}
    (same : LRAT.clauses lits offsets = input ++ declared ++ derived)
    (rules : ∀ c ∈ derived, Vesper.CertificateTheory.CheckedRule q c)
    (replay : LRAT.accepts lits offsets payload = true) (m : Vesper.CertificateTheory.Model q)
    (axioms_hold : holds (Vesper.CertificateTheory.assignment m) declared = true) :
    holds (Vesper.CertificateTheory.assignment m) input = false := by
  have derived_hold : holds (Vesper.CertificateTheory.assignment m) derived = true := by
    apply List.all_eq_true.mpr
    intro c hc
    obtain ⟨l, hl, equal⟩ := Vesper.CertificateTheory.checkedRule_sound (rules c hc) m
    exact List.any_eq_true.mpr ⟨l, hl, beq_iff_eq.mpr equal⟩
  have refuted := LRAT.accepts_sound replay (Vesper.CertificateTheory.assignment m)
  change holds _ (LRAT.clauses lits offsets) = false at refuted
  rwa [same, holds_append, holds_append, axioms_hold, derived_hold, Bool.and_true,
    Bool.and_true] at refuted

def wireLiteral (l : Literal) : Nat :=
  2 * (l.1 + 1) + (if l.2 then 0 else 1)

def wireClause (c : Clause) : List Nat := c.map wireLiteral

theorem checked_wire_clause {q : Query} {c : Clause} (proof : CheckedRule q c)
    (m : Model q) : ∃ lit ∈ wireClause c, assignment m (lit/2-1) != (lit%2 == 1) := by
  obtain ⟨⟨i,sign⟩, mem, val⟩ := checkedRule_sound proof m
  refine ⟨wireLiteral (i,sign), List.mem_map.mpr ⟨_,mem,rfl⟩, ?_⟩
  cases sign <;> simp_all [wireLiteral, Nat.mul_comm 2, Nat.add_mod]
  simpa only [show ((i + 1) * 2 + 1) / 2 - 1 = i by omega] using val

/-- The database for LRAT starts with exactly the external base; every appended
clause must have a checked rule for this particular external theory query. -/
theorem theory_refutation {q : Query} {base : List (List Nat)} {inferred : List Clause}
    {lrat : ByteArray} (checked : LRAT.acceptsClauses (base ++ inferred.map wireClause) lrat = true)
    (rules : ∀ c ∈ inferred, CheckedRule q c) (m : Model q) :
    ¬ ∀ c ∈ base, ∃ lit ∈ c, assignment m (lit/2-1) != (lit%2 == 1) := by
  intro model
  apply LRAT.acceptsClauses_sound checked (fun i => assignment m (i-1))
  intro c hc
  rcases List.mem_append.mp hc with orig | step
  · exact model c orig
  · obtain ⟨cl, mem, rfl⟩ := List.mem_map.mp step
    exact checked_wire_clause (rules cl mem) m

end Vesper.Kernel.TheoryRefutation
