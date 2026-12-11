import TensixFormal.Final
import TensixFormal.MT8
import TensixFormal.Layout
import TensixFormal.Witness
import TensixFormal.NonVacuity

/-! Axioms the main theorems depend on; `tools/check.sh` checks the output and the README
records it. -/

-- The soundness theorem and its two halves
#print axioms TensixFormal.matmul_tensix_sound
#print axioms TensixFormal.matmul_tensix_value_sound
#print axioms TensixFormal.census_sound
-- Composition
#print axioms TensixFormal.schedule_sound
#print axioms TensixFormal.operand_binding
#print axioms TensixFormal.cell_invariant
#print axioms TensixFormal.cell_word
#print axioms TensixFormal.lane_sound
#print axioms TensixFormal.step_sound
#print axioms TensixFormal.census_row
#print axioms TensixFormal.census_cell_row
#print axioms TensixFormal.not_skippable
-- Gadgets
#print axioms TensixFormal.mt4_lane_term
#print axioms TensixFormal.mt4_lane_term_unique
#print axioms TensixFormal.mt5_acc_term
#print axioms TensixFormal.mt8to10_final_rounding
#print axioms TensixFormal.specLaneTerm_floor
-- TENSIXALIGN row function against the specification
#print axioms TensixFormal.decodeAgrees_all
#print axioms TensixFormal.tensixAlignRow_live
#print axioms TensixFormal.tensixAlignRow_alignSpec
#print axioms TensixFormal.inTable_tensixAlign
-- Field, layout, committed tables
#print axioms TensixFormal.glP_prime
#print axioms TensixFormal.layout_step_1
#print axioms TensixFormal.tableTensixShift_rows
#print axioms TensixFormal.tableWidth32_rows
-- Satisfiability of gadget and schedule hypotheses
#print axioms TensixFormal.mt4_hypotheses_satisfiable
#print axioms TensixFormal.mt8to10_hypotheses_satisfiable
#print axioms TensixFormal.ScheduleDemo.schedule_constraints_hold
-- Non-vacuity on the small honest trace
#print axioms TensixFormal.matmul_tensix_sound_hypotheses_satisfiable
#print axioms TensixFormal.traceSmall_cells
#print axioms TensixFormal.traceSmall_cell_values
