import TensixFormal.Model
import TensixFormal.Lookups
import TensixFormal.MT8Core

/-!
# MT8 to MT10: normalisation, round-up bit and carry equal the specification's final rounding

On a row whose zero flag is 0. The zero path (flag 1) belongs to MT7 and MT11 and is not part
of this theorem.
-/

namespace TensixFormal

open Air

/-- **MT8..MT10, soundness of the final rounding.** For any row of field elements and step `s`
with zero flag 0: if the extracted MT8, MT9 and MT10 constraints vanish, the WIDTH32 lookup and
the six range checks hold, and `sum_abs` is the image of an integer `v` with `|v| < 2^29`, then
`v > 0`, `sum_width` is its bit length, the rounded significand `q + round_up - 2^23·carry` is
the specification's `f`, and `sum_width - 24 + carry` is the specification's `R - X`. -/
theorem mt8to10_final_rounding (lv nv pi : Row Fp) (s : ℕ) (hs : s < 2)
    -- the row is a nonzero row: `sum_is_zero = 0` (MT7's flag, stark.rs:709)
    (hz : lv (colStep s).sumIsZero = 0)
    -- stark.rs:745-748: (1 - z)(|V|·lift - (q·trunc + rem)) = 0
    (h8 : Air.constraint (mt8Index s) lv nv pi = 0)
    -- stark.rs:751: round_up is a bit
    (h9a : Air.constraint (mt8Index s + 1) lv nv pi = 0)
    -- stark.rs:754-761: (1 - z)(slack - ((2ru - 1)(2rem - trunc) + ru - 1)) = 0
    (h9c : Air.constraint (mt8Index s + 3) lv nv pi = 0)
    -- stark.rs:764: round_carry is a bit
    (h10a : Air.constraint (mt8Index s + 4) lv nv pi = 0)
    -- stark.rs:767-770: round_carry·(2^24 - q - round_up) = 0
    (h10c : Air.constraint (mt8Index s + 6) lv nv pi = 0)
    -- stark.rs:771-775: (1 - round_carry)((2^24 - q - round_up)·inv - 1) = 0
    (h10d : Air.constraint (mt8Index s + 7) lv nv pi = 0)
    -- ctl.rs:160-165: WIDTH32(sum_width; truncation_power, lifting_power), filter 1 - z;
    -- table luts/stark.rs:154-158 and 356-359
    (hW : (Air.lookup (stepLookupIndex s) lv nv pi).Holds)
    -- ctl.rs:166-167: RC16(normalized_lo), RC16(normalized_hi)
    (hqlo : (Air.lookup (stepLookupIndex s + 1) lv nv pi).Holds)
    (hqhi : (Air.lookup (stepLookupIndex s + 2) lv nv pi).Holds)
    -- ctl.rs:168-174: RC16(2^9·normalized_hi - 128·2^9), filter 1 - z
    (hqhis : (Air.lookup (stepLookupIndex s + 3) lv nv pi).Holds)
    -- ctl.rs:175: RC16(normalized_remainder)
    (hrem : (Air.lookup (stepLookupIndex s + 4) lv nv pi).Holds)
    -- ctl.rs:176-179: RC16(truncation_power - normalized_remainder - 1), filter 1 - z
    (hremb : (Air.lookup (stepLookupIndex s + 5) lv nv pi).Holds)
    -- ctl.rs:180: RC16(round_slack), filter 1 - z
    (hslack : (Air.lookup (stepLookupIndex s + 6) lv nv pi).Holds)
    -- MT7 (stark.rs:726-736): sum_abs = ±V with |V| < 2^29. Taken as a hypothesis, not derived here.
    (v : ℤ) (hv : |v| < 2 ^ 29) (hsum : lv (colStep s).sumAbs = (v : Fp)) :
    0 < v
      ∧ lv (colStep s).sumWidth = ((specT v.toNat + 1 : ℕ) : Fp)
      ∧ stepQ lv (colStep s) + lv (colStep s).roundUp - lv (colStep s).roundCarry * 8388608
          = ((specF v.toNat : ℕ) : Fp)
      ∧ lv (colStep s).sumWidth - 24 + lv (colStep s).roundCarry
          = ((specExponentOffset v.toNat : ℤ) : Fp) := by
  rw [abs_lt] at hv
  interval_cases s
  all_goals
    simp only [colStep, termColsAt, stepQ, limbs, Nat.reduceMul, Nat.reduceAdd] at hz hsum ⊢
    simp only [mt8Index, stepLookupIndex, Nat.reduceMul, Nat.reduceAdd,
      Air.constraint_at_94, Air.constraint_at_95, Air.constraint_at_97, Air.constraint_at_98,
      Air.constraint_at_100, Air.constraint_at_101, Air.constraint_at_116, Air.constraint_at_117,
      Air.constraint_at_119, Air.constraint_at_120, Air.constraint_at_122, Air.constraint_at_123,
      Air.lookup_at_78, Air.lookup_at_79, Air.lookup_at_80, Air.lookup_at_81, Air.lookup_at_82,
      Air.lookup_at_83, Air.lookup_at_84, Air.lookup_at_86, Air.lookup_at_87, Air.lookup_at_88,
      Air.lookup_at_89, Air.lookup_at_90, Air.lookup_at_91, Air.lookup_at_92,
      Air.Lookup.Holds, InTable, width32Trunc, width32Lift,
      Air.constraint_94, Air.constraint_95, Air.constraint_97, Air.constraint_98,
      Air.constraint_100, Air.constraint_101,
      Air.constraint_116, Air.constraint_117, Air.constraint_119, Air.constraint_120,
      Air.constraint_122, Air.constraint_123,
      Air.lookup_78, Air.lookup_79, Air.lookup_80, Air.lookup_81, Air.lookup_82, Air.lookup_83,
      Air.lookup_84, Air.lookup_86, Air.lookup_87, Air.lookup_88, Air.lookup_89, Air.lookup_90,
      Air.lookup_91, Air.lookup_92, hz, sub_zero, forall_const]
      at h8 h9a h9c h10a h10c h10d hW hqlo hqhi hqhis hrem hremb hslack
  · exact round_core (lv 235) (lv 237) (lv 238) (lv 239) (lv 240) (lv 241) (lv 242) (lv 243) (lv 244) (lv 245) (lv 246)
      v ⟨by omega, by omega⟩ hsum hW hqlo hqhi
      (by obtain ⟨n, hn, h⟩ := hqhis; exact ⟨n, hn, by rw [← h]; ring⟩)
      hrem
      (by obtain ⟨n, hn, h⟩ := hremb; exact ⟨n, hn, by rw [← h]; ring⟩)
      hslack
      (by linear_combination h8) (by linear_combination h9a) (by linear_combination h9c)
      (by linear_combination h10a) (by linear_combination h10c) (by linear_combination h10d)
  · exact round_core (lv 259) (lv 261) (lv 262) (lv 263) (lv 264) (lv 265) (lv 266) (lv 267) (lv 268) (lv 269) (lv 270)
      v ⟨by omega, by omega⟩ hsum hW hqlo hqhi
      (by obtain ⟨n, hn, h⟩ := hqhis; exact ⟨n, hn, by rw [← h]; ring⟩)
      hrem
      (by obtain ⟨n, hn, h⟩ := hremb; exact ⟨n, hn, by rw [← h]; ring⟩)
      hslack
      (by linear_combination h8) (by linear_combination h9a) (by linear_combination h9c)
      (by linear_combination h10a) (by linear_combination h10c) (by linear_combination h10d)

end TensixFormal
