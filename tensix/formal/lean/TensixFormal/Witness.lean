import TensixFormal.MT4
import TensixFormal.MT8

/-!
# The hypotheses of the theorems can be met

A theorem with contradictory hypotheses would hold for a wrong reason. Here one concrete row is
given for each theorem that satisfies all of its hypotheses: lane 0 with zero products and shift
0 (`P = 1`, `Y = 0`, `r' = 1`), and step 0 with `|V| = 2^23` (width 24, `q = 2^23`, no rounding).
-/

namespace TensixFormal

open Air

/-- Lane 0: `shift_power = 1`, `value_hi = 2^12` (so `Y = 0`), `remainder_lo = 1`. -/
def witnessRow4 : Row Fp := fun i =>
  if i = 195 then 1 else if i = 197 then 4096 else if i = 198 then 1 else 0

theorem mt4_hypotheses_satisfiable :
    Air.constraint (mt4Index 0) witnessRow4 0 0 = 0
      ∧ Air.constraint (mt4Index 0 + 1) witnessRow4 0 0 = 0
      ∧ (Air.lookup (laneShiftLookupIndex 0) witnessRow4 0 0).Holds
      ∧ (∀ k < 6, (Air.lookup (laneTermRangeLookupIndex 0 + k) witnessRow4 0 0).Holds)
      ∧ (∀ j < 8, |(0 : ℤ)| ≤ 3600 ∧ witnessRow4 (colAligned (8 * 0 + j)) = ((0 : ℤ) : Fp)) := by
  refine ⟨?_, ?_, ?_, ?_, ?_⟩
  · simp only [mt4Index, Nat.reduceMul, Nat.reduceAdd, Air.constraint_at_60, Air.constraint_60,
      witnessRow4]
    decide
  · simp only [mt4Index, Nat.reduceMul, Nat.reduceAdd, Air.constraint_at_61, Air.constraint_61,
      witnessRow4]
    decide
  · intro _
    simp only [laneShiftLookupIndex, Nat.reduceAdd, Air.lookup_at_36, Air.lookup_36, InTable,
      witnessRow4]
    exact ⟨0, by norm_num, by decide, by decide⟩
  · intro k hk _
    interval_cases k
    · exact ⟨0, by norm_num, by decide⟩
    · exact ⟨32768, by norm_num, by decide⟩
    · exact ⟨1, by norm_num, by decide⟩
    · exact ⟨0, by norm_num, by decide⟩
    · exact ⟨0, by norm_num, by decide⟩
    · exact ⟨0, by norm_num, by decide⟩
  · intro j hj
    refine ⟨by norm_num, ?_⟩
    interval_cases j <;> decide

/-- Step 0: `sum_abs = 2^23`, `sum_width = 24`, `trunc = lift = 1`, `normalized_hi = 128`,
`carry_slack_inverse = (2^23)⁻¹`; everything else 0. -/
def witnessRow8 : Row Fp := fun i =>
  if i = 235 then 8388608 else if i = 237 then 24 else if i = 238 then 1 else if i = 239 then 1
  else if i = 241 then 128 else if i = 246 then 18446741870391329281 else 0

theorem mt8to10_hypotheses_satisfiable :
    witnessRow8 (colStep 0).sumIsZero = 0
      ∧ (∀ k ∈ [0, 1, 3, 4, 6, 7], Air.constraint (mt8Index 0 + k) witnessRow8 0 0 = 0)
      ∧ (∀ k < 7, (Air.lookup (stepLookupIndex 0 + k) witnessRow8 0 0).Holds)
      ∧ |(8388608 : ℤ)| < 2 ^ 29 ∧ witnessRow8 (colStep 0).sumAbs = ((8388608 : ℤ) : Fp) := by
  refine ⟨by decide, ?_, ?_, by norm_num, by decide⟩
  · intro k hk
    simp only [List.mem_cons, List.not_mem_nil, or_false] at hk
    rcases hk with rfl | rfl | rfl | rfl | rfl | rfl <;>
      simp only [mt8Index, Nat.reduceMul, Nat.reduceAdd, Air.constraint_at_94,
        Air.constraint_at_95, Air.constraint_at_97, Air.constraint_at_98, Air.constraint_at_100,
        Air.constraint_at_101, Air.constraint_94, Air.constraint_95, Air.constraint_97,
        Air.constraint_98, Air.constraint_100, Air.constraint_101, witnessRow8] <;>
      decide
  · intro k hk _
    interval_cases k
    · exact ⟨24, by norm_num, by norm_num, by decide, by decide, by decide⟩
    · exact ⟨0, by norm_num, by decide⟩
    · exact ⟨128, by norm_num, by decide⟩
    · exact ⟨0, by norm_num, by decide⟩
    · exact ⟨0, by norm_num, by decide⟩
    · exact ⟨0, by norm_num, by decide⟩
    · exact ⟨0, by norm_num, by decide⟩

end TensixFormal
