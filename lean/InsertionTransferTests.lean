import InsertionTransfer

-- Fixed regression data from the second and third goal requests emitted
-- for the production insertion helper by vesper-verify-source/kernel-audit.
-- checkDerived checks live streams without depending on these fixtures.
namespace Vesper.ComaTranslation.InsertionTests
open Kernel Insertion

def decision := GoalInput.fromTables
  #[0,0,0,1,4,4,2,1,4,4,2,4,4,2,4,1,4]
  #[0,0,0,0,0,3,4,0,0,7,8,10,6,11,0,14,14]
  #[0,0,0,0,2,1,5,0,2,1,9,6,10,12,0,0,13] 16 []
def writes := GoalInput.fromTables
  #[0,0,0,1,4,4,2,1,4,4,2,1,4,4,2,1,4,4,2,4,4,2,4,4,2,2,4,1,4]
  #[0,0,0,0,0,3,4,0,0,7,8,0,0,11,12,0,0,15,16,6,14,19,10,18,22,21,0,26,26]
  #[0,0,0,0,1,2,5,0,2,1,9,0,1,2,13,0,2,1,17,14,6,20,18,10,23,24,0,0,25] 28 []

theorem comparator_request : decision.any (validates id (decisionFormula true false true)) = true := by
  decide +kernel

theorem payload_request : writes.any (validates id (writeFormula true true)) = true := by
  decide +kernel

theorem wrong_dictionary : decision.any (validates id (decisionFormula false true true)) = false := by
  decide +kernel

theorem aliased_inputs :
    writes.any (validates (fun i => if i = first then second else i) (writeFormula true true)) = false := by
  decide +kernel

theorem extra_hypothesis :
    decision.any (fun q => validates id (decisionFormula true false true)
      { q with declared := [q.root] }) = false := by
  decide +kernel

theorem incorrect_edge :
    decision.any (fun q => validates id (decisionFormula true false true)
      { q with nodes := q.nodes.setIfInBounds q.root (.implies q.root q.root) }) = false := by
  decide +kernel

theorem missing_final_write :
    writes.any (validates id (writeFormula true false)) = false := by
  decide +kernel

theorem wrong_shift_payload :
    writes.any (validates id (writeFormula false true)) = false := by
  decide +kernel

theorem skipped_pair :
    decision.any (validates id (decisionFormula true false false)) = false := by
  decide +kernel

theorem substituted_recipe :
    decision.any (validates id (writeFormula true true)) = false := by
  decide +kernel

end Vesper.ComaTranslation.InsertionTests
