import KernelAcceptance
import KernelReceiptMain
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
#audit_receipt_theorem Vesper.Kernel.Frame.read_sound
#audit_receipt_theorem Vesper.Kernel.Frame.check_trace
#audit_receipt_theorem Vesper.Kernel.RUP.replay_sound
#audit_receipt_theorem Vesper.Kernel.LRAT.accepts_sound
#audit_receipt_theorem Vesper.ReceiptModel.acceptModel_sound
#audit_receipt_theorem Vesper.CertificateTheory.checkedRule_sound
#audit_receipt_theorem Vesper.Kernel.WordAIG.check_sound
#audit_receipt_theorem Vesper.Kernel.Mixed.check_sound
#audit_receipt_theorem Vesper.Kernel.Datatype.check_sound
#audit_receipt_theorem Vesper.Kernel.Datatype.checkWitness_sound
#audit_receipt_theorem Vesper.Kernel.Stream.check_sound
#audit_receipt_theorem Vesper.Kernel.Acceptance.accepted_exact_obligation
#audit_receipt_theorem Vesper.Kernel.CLI.verify_sound

#audit_receipt_theorem Vesper.Kernel.CLI.checkBytes_sound
