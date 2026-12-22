import KernelAcceptance
import KernelReceiptEntry
import Lean.Elab.Command
import Lean.Util.CollectAxioms

/- Audit dependencies of the declarations the receipt entry points actually
   compose. These are Lean's foundational axioms; source-declared premises
   are explicit arguments to the exact-obligation theorem. -/
open Lean Elab Command in
elab "#audit_receipt_theorem " id:ident : command => do
  let name ← liftCoreM (realizeGlobalConstNoOverloadWithInfo id)
  let .thmInfo _ ← getConstInfo name | throwErrorAt id "expected a theorem"
  let allowed := [``propext, ``Classical.choice, ``Quot.sound]
  let axioms ← collectAxioms name
  for dep in axioms do
    unless allowed.contains dep do
      throwErrorAt id "{name} depends on undeclared axiom {dep}"
  logInfo m!"{name}: {axioms.qsort Name.lt}"

#audit_receipt_theorem Vesper.KernelReceipt.readLE64_spec
#audit_receipt_theorem Vesper.KernelReceipt.decodeActions_iff
#audit_receipt_theorem Vesper.KernelReceipt.kernelWord_eq_word
#audit_receipt_theorem Vesper.KernelReceipt.sourceVarint_iff
#audit_receipt_theorem Vesper.Kernel.RUP.scan_eq_fold
#audit_receipt_theorem Vesper.Kernel.RUP.sourceCheck_sound
#audit_receipt_theorem Vesper.Kernel.Frame.read_sound
#audit_receipt_theorem Vesper.Kernel.Frame.check_trace
#audit_receipt_theorem Vesper.Kernel.RUP.replay_sound
#audit_receipt_theorem Vesper.Kernel.LRAT.accepts_sound
#audit_receipt_theorem Vesper.Kernel.LRAT.acceptsMixed_sound
#audit_receipt_theorem Vesper.Kernel.LRAT.acceptsClauses_sound
#audit_receipt_theorem Vesper.Kernel.GoalInput.check_sound
#audit_receipt_theorem Vesper.ReceiptModel.acceptModel_sound
#audit_receipt_theorem Vesper.CertificateTheory.checkInteger_sound
#audit_receipt_theorem Vesper.CertificateTheory.checkSplit_sound
#audit_receipt_theorem Vesper.CertificateTheory.EqProof.sound
#audit_receipt_theorem Vesper.CertificateTheory.Descends.sound
#audit_receipt_theorem Vesper.CertificateTheory.checkedRule_sound
#audit_receipt_theorem Vesper.Kernel.WordAIG.check_sound
#audit_receipt_theorem Vesper.Kernel.Mixed.read_signed_exact
#audit_receipt_theorem Vesper.Kernel.Mixed.check_sound
#audit_receipt_theorem Vesper.Kernel.Datatype.check_sound
#audit_receipt_theorem Vesper.Kernel.Datatype.checkWitness_sound
#audit_receipt_theorem Vesper.Kernel.Datatype.InhabitedQuery.model
#audit_receipt_theorem Vesper.Kernel.Datatype.checkWitness_excludes_refutation
#audit_receipt_theorem Vesper.Kernel.Acceptance.model_evaluates
#audit_receipt_theorem Vesper.Kernel.Acceptance.accepted_excludes_refutation
#audit_receipt_theorem Vesper.Kernel.Acceptance.component_verdicts_disjoint
#audit_receipt_theorem Vesper.Kernel.Stream.check_sound
#audit_receipt_theorem Vesper.Kernel.Acceptance.accepted_exact_obligation
#audit_receipt_theorem Vesper.Kernel.CLI.verify_sound

#audit_receipt_theorem Vesper.Kernel.CLI.checkBytes_sound
#audit_receipt_theorem Vesper.Kernel.CLI.run_sound
#audit_receipt_theorem Vesper.Kernel.CLI.readPins_sound
#audit_receipt_theorem main_sound
