import TensixFormal.Model

/-!
# The structured column layout agrees with the extracted column names

`Model.lean` addresses columns through `colLaneTerm`, `colStep` and friends; the theorems state
their conclusions with them. Here each such index is proved equal to the index the Rust column
map gives the field of that name (`Air.Col`, generated from the dump). Every proof is `rfl`.
-/

namespace TensixFormal

open Air

theorem layout_lane_terms :
    colLaneTerm 0 =
        ⟨Col.lane_terms_0_shift_power, Col.lane_terms_0_value_lo, Col.lane_terms_0_value_hi, Col.lane_terms_0_remainder_lo, Col.lane_terms_0_remainder_hi, Col.lane_terms_0_remainder_bound_lo, Col.lane_terms_0_remainder_bound_hi⟩
      ∧ colLaneTerm 1 =
        ⟨Col.lane_terms_1_shift_power, Col.lane_terms_1_value_lo, Col.lane_terms_1_value_hi, Col.lane_terms_1_remainder_lo, Col.lane_terms_1_remainder_hi, Col.lane_terms_1_remainder_bound_lo, Col.lane_terms_1_remainder_bound_hi⟩
      ∧ colLaneTerm 2 =
        ⟨Col.lane_terms_2_shift_power, Col.lane_terms_2_value_lo, Col.lane_terms_2_value_hi, Col.lane_terms_2_remainder_lo, Col.lane_terms_2_remainder_hi, Col.lane_terms_2_remainder_bound_lo, Col.lane_terms_2_remainder_bound_hi⟩
      ∧ colLaneTerm 3 =
        ⟨Col.lane_terms_3_shift_power, Col.lane_terms_3_value_lo, Col.lane_terms_3_value_hi, Col.lane_terms_3_remainder_lo, Col.lane_terms_3_remainder_hi, Col.lane_terms_3_remainder_bound_lo, Col.lane_terms_3_remainder_bound_hi⟩ :=
  ⟨rfl, rfl, rfl, rfl⟩

theorem layout_lanes :
    colLaneAnchor 0 = Col.lanes_0_anchor ∧ colLaneLive 0 = Col.lanes_0_live
      ∧ colLaneAnchor 1 = Col.lanes_1_anchor ∧ colLaneLive 1 = Col.lanes_1_live
      ∧ colLaneAnchor 2 = Col.lanes_2_anchor ∧ colLaneLive 2 = Col.lanes_2_live
      ∧ colLaneAnchor 3 = Col.lanes_3_anchor ∧ colLaneLive 3 = Col.lanes_3_live :=
  ⟨rfl, rfl, rfl, rfl, rfl, rfl, rfl, rfl⟩

theorem layout_aligned_products :
    (List.range 32).map colAligned =
      [Col.aligned_products_0, Col.aligned_products_1, Col.aligned_products_2, Col.aligned_products_3, Col.aligned_products_4, Col.aligned_products_5, Col.aligned_products_6, Col.aligned_products_7, Col.aligned_products_8, Col.aligned_products_9, Col.aligned_products_10, Col.aligned_products_11, Col.aligned_products_12, Col.aligned_products_13, Col.aligned_products_14, Col.aligned_products_15, Col.aligned_products_16, Col.aligned_products_17, Col.aligned_products_18, Col.aligned_products_19, Col.aligned_products_20, Col.aligned_products_21, Col.aligned_products_22, Col.aligned_products_23, Col.aligned_products_24, Col.aligned_products_25, Col.aligned_products_26, Col.aligned_products_27, Col.aligned_products_28, Col.aligned_products_29, Col.aligned_products_30, Col.aligned_products_31] :=
  rfl

theorem layout_acc_in :
    colAccInExponent = Col.acc_in_exponent ∧ colAccInSignificand = Col.acc_in_significand :=
  ⟨rfl, rfl⟩

theorem layout_step_0 :
    colStep 0 =
      { accTerm := ⟨Col.steps_0_acc_term_shift_power, Col.steps_0_acc_term_value_lo, Col.steps_0_acc_term_value_hi, Col.steps_0_acc_term_remainder_lo, Col.steps_0_acc_term_remainder_hi, Col.steps_0_acc_term_remainder_bound_lo, Col.steps_0_acc_term_remainder_bound_hi⟩
        commonExponent := Col.steps_0_common_exponent
        sumSign := Col.steps_0_sum_sign
        sumAbs := Col.steps_0_sum_abs
        sumIsZero := Col.steps_0_sum_is_zero
        sumWidth := Col.steps_0_sum_width
        truncationPower := Col.steps_0_truncation_power
        liftingPower := Col.steps_0_lifting_power
        normalizedLo := Col.steps_0_normalized_lo
        normalizedHi := Col.steps_0_normalized_hi
        normalizedRemainder := Col.steps_0_normalized_remainder
        roundUp := Col.steps_0_round_up
        roundSlack := Col.steps_0_round_slack
        roundCarry := Col.steps_0_round_carry
        carrySlackInverse := Col.steps_0_carry_slack_inverse
        outSign := Col.steps_0_out_sign
        outExponent := Col.steps_0_out_exponent
        outSignificand := Col.steps_0_out_significand } :=
  rfl

theorem layout_step_1 :
    colStep 1 =
      { accTerm := ⟨Col.steps_1_acc_term_shift_power, Col.steps_1_acc_term_value_lo, Col.steps_1_acc_term_value_hi, Col.steps_1_acc_term_remainder_lo, Col.steps_1_acc_term_remainder_hi, Col.steps_1_acc_term_remainder_bound_lo, Col.steps_1_acc_term_remainder_bound_hi⟩
        commonExponent := Col.steps_1_common_exponent
        sumSign := Col.steps_1_sum_sign
        sumAbs := Col.steps_1_sum_abs
        sumIsZero := Col.steps_1_sum_is_zero
        sumWidth := Col.steps_1_sum_width
        truncationPower := Col.steps_1_truncation_power
        liftingPower := Col.steps_1_lifting_power
        normalizedLo := Col.steps_1_normalized_lo
        normalizedHi := Col.steps_1_normalized_hi
        normalizedRemainder := Col.steps_1_normalized_remainder
        roundUp := Col.steps_1_round_up
        roundSlack := Col.steps_1_round_slack
        roundCarry := Col.steps_1_round_carry
        carrySlackInverse := Col.steps_1_carry_slack_inverse
        outSign := Col.steps_1_out_sign
        outExponent := Col.steps_1_out_exponent
        outSignificand := Col.steps_1_out_significand } :=
  rfl

end TensixFormal
