import TensixFormal.Model
import TensixFormal.Lookups
import TensixFormal.MT4Core

/-!
# MT4: the lane term equals the specification's `U_L`

The hypotheses are the extracted constraints and lookups of `Generated.lean`, selected by their
position in the Rust emission order. The Rust lines each of them comes from are cited next to
the hypothesis.
-/

namespace TensixFormal

open Air

/-- **MT4, soundness of the lane term.** For any row of field elements and any lane `l`:
if the two MT4 constraints vanish, the TENSIXSHIFT lookup and the six range checks of the lane
term hold, and the lane's eight aligned products are images of integers of magnitude at most
3600, then the lane-term columns are images of integers `Y`, `r`, `b` for which the two
identities hold over the integers (no wrap-around), `r` is the remainder, and `Y` is the
specification's `U_L` for the shift `d` the lookup key denotes. -/
theorem mt4_lane_term (lv nv pi : Row Fp) (l : ℕ) (hl : l < 4)
    -- stark.rs:611-615 (`eval_term`, called at stark.rs:693-695): 2x + P = 2P·Y + r'
    (hId : Air.constraint (mt4Index l) lv nv pi = 0)
    -- stark.rs:616-618: r' + bound + 1 = 2P
    (hSl : Air.constraint (mt4Index l + 1) lv nv pi = 0)
    -- ctl.rs:131-143: TENSIXSHIFT(X - anchor - 108·live; shift_power); table luts/tensix.rs:115-118
    (hShift : (Air.lookup (laneShiftLookupIndex l) lv nv pi).Holds)
    -- ctl.rs:75-86 (`term_range_checks`, called at ctl.rs:153-155): RC16 of value_lo, 8·value_hi,
    -- remainder_lo, 4·remainder_hi, remainder_bound_lo, 4·remainder_bound_hi
    (hRC : ∀ k < 6, (Air.lookup (laneTermRangeLookupIndex l + k) lv nv pi).Holds)
    -- TENSIXALIGN's first value column (ctl.rs:99-119; luts/tensix.rs:88-95): each aligned product
    -- is a signed integer of magnitude at most 3600. Taken as a hypothesis, not derived here.
    (a : ℕ → ℤ) (ha : ∀ j < 8, |a j| ≤ 3600 ∧ lv (colAligned (8 * l + j)) = (a j : Fp)) :
    ∃ (d : ℕ) (Y r b : ℤ),
      d ≤ 255 ∧ laneShiftKey lv l = (d : Fp)
        ∧ termValue lv (colLaneTerm l) = (Y : Fp)
        ∧ termRemainder lv (colLaneTerm l) = (r : Fp)
        ∧ termBound lv (colLaneTerm l) = (b : Fp)
        ∧ 2 * ((∑ j ∈ Finset.range 8, a j) * 2 ^ 13) + 2 ^ (min d 29) = 2 * 2 ^ (min d 29) * Y + r
        ∧ r + b + 1 = 2 * 2 ^ (min d 29)
        ∧ 0 ≤ r ∧ 0 ≤ b
        ∧ Y = specLaneTerm (∑ j ∈ Finset.range 8, a j) d
        ∧ r = (2 * ((∑ j ∈ Finset.range 8, a j) * 2 ^ 13) + 2 ^ (min d 29)) % (2 * 2 ^ (min d 29)) := by
  have a0 := ha 0 (by norm_num)
  have a1 := ha 1 (by norm_num)
  have a2 := ha 2 (by norm_num)
  have a3 := ha 3 (by norm_num)
  have a4 := ha 4 (by norm_num)
  have a5 := ha 5 (by norm_num)
  have a6 := ha 6 (by norm_num)
  have a7 := ha 7 (by norm_num)
  have rc0 := hRC 0 (by norm_num)
  have rc1 := hRC 1 (by norm_num)
  have rc2 := hRC 2 (by norm_num)
  have rc3 := hRC 3 (by norm_num)
  have rc4 := hRC 4 (by norm_num)
  have rc5 := hRC 5 (by norm_num)
  clear ha hRC
  rw [abs_le] at a0 a1 a2 a3 a4 a5 a6 a7
  have hS : -28800 ≤ (∑ j ∈ Finset.range 8, a j) ∧ (∑ j ∈ Finset.range 8, a j) ≤ 28800 := by
    simp only [Finset.sum_range_succ, Finset.sum_range_zero]
    constructor <;> omega
  interval_cases l
  all_goals
    simp only [mt4Index, laneShiftLookupIndex, laneTermRangeLookupIndex, Nat.reduceMul,
      Nat.reduceAdd, Air.constraint_at_60, Air.constraint_at_61, Air.constraint_at_68,
      Air.constraint_at_69, Air.constraint_at_76, Air.constraint_at_77, Air.constraint_at_84,
      Air.constraint_at_85, Air.lookup_at_36, Air.lookup_at_37, Air.lookup_at_38, Air.lookup_at_39,
      Air.lookup_at_42, Air.lookup_at_43, Air.lookup_at_44, Air.lookup_at_45, Air.lookup_at_46,
      Air.lookup_at_47, Air.lookup_at_48, Air.lookup_at_49, Air.lookup_at_50, Air.lookup_at_51,
      Air.lookup_at_52, Air.lookup_at_53, Air.lookup_at_54, Air.lookup_at_55, Air.lookup_at_56,
      Air.lookup_at_57, Air.lookup_at_58, Air.lookup_at_59, Air.lookup_at_60, Air.lookup_at_61,
      Air.lookup_at_62, Air.lookup_at_63, Air.lookup_at_64, Air.lookup_at_65,
      Air.Lookup.Holds, InTable, forall_const, tensixShiftPower,
      Air.constraint_60, Air.constraint_61, Air.constraint_68, Air.constraint_69,
      Air.constraint_76, Air.constraint_77, Air.constraint_84, Air.constraint_85,
      Air.lookup_36, Air.lookup_37, Air.lookup_38, Air.lookup_39,
      Air.lookup_42, Air.lookup_43, Air.lookup_44, Air.lookup_45, Air.lookup_46, Air.lookup_47,
      Air.lookup_48, Air.lookup_49, Air.lookup_50, Air.lookup_51, Air.lookup_52, Air.lookup_53,
      Air.lookup_54, Air.lookup_55, Air.lookup_56, Air.lookup_57, Air.lookup_58, Air.lookup_59,
      Air.lookup_60, Air.lookup_61, Air.lookup_62, Air.lookup_63, Air.lookup_64, Air.lookup_65,
      colAligned]
      at hId hSl hShift rc0 rc1 rc2 rc3 rc4 rc5 a0 a1 a2 a3 a4 a5 a6 a7
    obtain ⟨d, hd, hkey, hP⟩ := hShift
    simp only [laneShiftKey, termValue, termRemainder, termBound, limbs, colLaneTerm, termColsAt,
      colStep, colLaneAnchor, colLaneLive, Nat.reduceMul, Nat.reduceAdd, Nat.reduceDiv]
    have core := laneTerm_core _ _ _ _ _ _ _
      (((a 0 : Fp) + (a 1 : Fp) + (a 2 : Fp) + (a 3 : Fp) + (a 4 : Fp) + (a 5 : Fp) + (a 6 : Fp)
        + (a 7 : Fp)) * 8192)
      (∑ j ∈ Finset.range 8, a j) d hS
      (by simp only [Finset.sum_range_succ, Finset.sum_range_zero]; push_cast; ring)
      hP rc0 rc1 rc2 rc3 rc4 rc5
      (by rw [← a0.2, ← a1.2, ← a2.2, ← a3.2, ← a4.2, ← a5.2, ← a6.2, ← a7.2]
          linear_combination hId)
      (by linear_combination hSl)
    obtain ⟨Y, r, b, h1, h2, h3, h4, h5, h6, h7, h8, h9⟩ := core
    exact ⟨d, Y, r, b, hd, by rw [← hkey]; ring, h1, h2, h3, h4, h5, h6, h7, h8, h9⟩

/-- **MT4, uniqueness.** Two rows that satisfy the MT4 constraints and lookups of lane `l` with
the same aligned products and the same shift key have the same lane term, remainder and slack
(as recomposed values; the limb splits themselves are not unique). -/
theorem mt4_lane_term_unique (lv nv pi lv' nv' pi' : Row Fp) (l : ℕ) (hl : l < 4)
    (hId : Air.constraint (mt4Index l) lv nv pi = 0)
    (hSl : Air.constraint (mt4Index l + 1) lv nv pi = 0)
    (hShift : (Air.lookup (laneShiftLookupIndex l) lv nv pi).Holds)
    (hRC : ∀ k < 6, (Air.lookup (laneTermRangeLookupIndex l + k) lv nv pi).Holds)
    (hId' : Air.constraint (mt4Index l) lv' nv' pi' = 0)
    (hSl' : Air.constraint (mt4Index l + 1) lv' nv' pi' = 0)
    (hShift' : (Air.lookup (laneShiftLookupIndex l) lv' nv' pi').Holds)
    (hRC' : ∀ k < 6, (Air.lookup (laneTermRangeLookupIndex l + k) lv' nv' pi').Holds)
    (a : ℕ → ℤ) (ha : ∀ j < 8, |a j| ≤ 3600 ∧ lv (colAligned (8 * l + j)) = (a j : Fp))
    (ha' : ∀ j < 8, |a j| ≤ 3600 ∧ lv' (colAligned (8 * l + j)) = (a j : Fp))
    (hkey : laneShiftKey lv l = laneShiftKey lv' l) :
    termValue lv (colLaneTerm l) = termValue lv' (colLaneTerm l)
      ∧ termRemainder lv (colLaneTerm l) = termRemainder lv' (colLaneTerm l)
      ∧ termBound lv (colLaneTerm l) = termBound lv' (colLaneTerm l) := by
  obtain ⟨d, Y, r, b, hd, hk, hY, hr, hb, -, hs, -, -, hYs, hrs⟩ :=
    mt4_lane_term lv nv pi l hl hId hSl hShift hRC a ha
  obtain ⟨d', Y', r', b', hd', hk', hY', hr', hb', -, hs', -, -, hYs', hrs'⟩ :=
    mt4_lane_term lv' nv' pi' l hl hId' hSl' hShift' hRC' a ha'
  have hdd : d = d' := by
    have h : ((d : ℤ) : Fp) = ((d' : ℤ) : Fp) := by
      push_cast; rw [← hk, ← hk', hkey]
    have := int_eq_of_cast_eq h (by rw [abs_lt]; constructor <;> omega)
    omega
  subst hdd
  have hrr : r = r' := by rw [hrs, hrs']
  have hbb : b = b' := by omega
  rw [hY, hY', hr, hr', hb, hb', hYs, hYs', hrr, hbb]
  exact ⟨rfl, rfl, rfl⟩

end TensixFormal
