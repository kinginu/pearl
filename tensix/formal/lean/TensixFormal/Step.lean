import TensixFormal.Trace
import TensixFormal.Rep
import TensixFormal.MT4
import TensixFormal.MT5
import TensixFormal.MT8
import TensixFormal.StepCore

/-!
# One accumulation step is sound

Composition of MT4 (lane terms), MT5 (accumulator term), MT6 (common exponent), MT7 (signed sum,
zero flag), MT8 to MT10 (normalisation and rounding) and MT11 (output mux and exponent guard):
on any row satisfying its every-row constraints and its lookups, step `s` maps a represented
accumulator word and two represented lanes to the representation of `Spec.stepCore`.
-/

namespace TensixFormal

open Air

theorem nat_eq_of_cast_eq {a b : ℕ} (h : (a : Fp) = (b : Fp)) (ha : a < 2 ^ 32) (hb : b < 2 ^ 32) :
    a = b := by
  have h' : ((a : ℤ) : Fp) = ((b : ℤ) : Fp) := by push_cast; exact h
  have := int_eq_of_cast_eq h' (by rw [abs_lt]; constructor <;> omega)
  omega

/-- The lane and step constraints (indices 54 to 129) are every-row. -/
theorem kind_lanes_steps (i : ℕ) (h1 : 54 ≤ i) (h2 : i < 130) : Air.kind i = .everyRow := by
  interval_cases i <;> rfl

/-- The MT6, MT7 and MT11 constraints of step `s` and its exponent guard, as equations between
the named columns. -/
theorem step_row_facts (lv nv pi : Row Fp) (hC : RowConstraints lv nv pi) (hL : RowLookups lv nv pi)
    (s : ℕ) (hs : s < 2) :
    -- stark.rs:716-724 (MT6)
    laneShiftKey lv (2 * s) * laneShiftKey lv (2 * s + 1)
        * (lv (colStep s).commonExponent - stepInExponent lv s) = 0
      -- stark.rs:726-742 (MT7)
      ∧ lv (colStep s).sumAbs = (1 - 2 * lv (colStep s).sumSign)
          * (termValue lv (colLaneTerm (2 * s)) + termValue lv (colLaneTerm (2 * s + 1))
            + (1 - 2 * stepInSign lv s) * termValue lv (colStep s).accTerm)
      ∧ lv (colStep s).sumSign * (lv (colStep s).sumSign - 1) = 0
      ∧ lv (colStep s).sumIsZero * (lv (colStep s).sumIsZero - 1) = 0
      ∧ lv (colStep s).sumIsZero * lv (colStep s).sumAbs = 0
      ∧ lv (colStep s).sumIsZero * lv (colStep s).sumSign = 0
      -- stark.rs:777-790 (MT11)
      ∧ (1 - lv (colStep s).sumIsZero) * (lv (colStep s).outExponent
          - (lv (colStep s).commonExponent + lv (colStep s).sumWidth - 24 + lv (colStep s).roundCarry)) = 0
      ∧ (1 - lv (colStep s).sumIsZero) * (lv (colStep s).outSignificand
          - (stepQ lv (colStep s) + lv (colStep s).roundUp - lv (colStep s).roundCarry * 8388608)) = 0
      ∧ (1 - lv (colStep s).sumIsZero) * (lv (colStep s).outSign - lv (colStep s).sumSign) = 0
      ∧ lv (colStep s).sumIsZero * lv (colStep s).outExponent = 0
      ∧ lv (colStep s).sumIsZero * lv (colStep s).outSignificand = 0
      ∧ lv (colStep s).sumIsZero * lv (colStep s).outSign = 0
      -- ctl.rs:181-184: RC16(254 - out_exponent)
      ∧ ∃ n : ℕ, n < 65536 ∧ 254 - lv (colStep s).outExponent = (n : Fp) := by
  have hc : ∀ i, 54 ≤ i → i < 130 → Air.constraint i lv nv pi = 0 := fun i h1 h2 =>
    hC i (by unfold Air.numConstraints; omega) (kind_lanes_steps i h1 h2)
  interval_cases s
  · have c0 := hc 88 (by norm_num) (by norm_num)
    have c1 := hc 89 (by norm_num) (by norm_num)
    have c2 := hc 90 (by norm_num) (by norm_num)
    have c3 := hc 91 (by norm_num) (by norm_num)
    have c4 := hc 92 (by norm_num) (by norm_num)
    have c5 := hc 93 (by norm_num) (by norm_num)
    have c6 := hc 102 (by norm_num) (by norm_num)
    have c7 := hc 103 (by norm_num) (by norm_num)
    have c8 := hc 104 (by norm_num) (by norm_num)
    have c9 := hc 105 (by norm_num) (by norm_num)
    have c10 := hc 106 (by norm_num) (by norm_num)
    have c11 := hc 107 (by norm_num) (by norm_num)
    have l0 := hL 85 (by unfold Air.numLookups; omega)
    simp only [Air.constraint_at_88, Air.constraint_at_89, Air.constraint_at_90,
      Air.constraint_at_91, Air.constraint_at_92, Air.constraint_at_93, Air.constraint_at_102,
      Air.constraint_at_103, Air.constraint_at_104, Air.constraint_at_105, Air.constraint_at_106,
      Air.constraint_at_107, Air.lookup_at_85,
      Air.constraint_88, Air.constraint_89, Air.constraint_90,
      Air.constraint_91, Air.constraint_92, Air.constraint_93, Air.constraint_102,
      Air.constraint_103, Air.constraint_104, Air.constraint_105, Air.constraint_106,
      Air.constraint_107, Air.lookup_85, Air.Lookup.Holds, InTable, forall_const]
      at c0 c1 c2 c3 c4 c5 c6 c7 c8 c9 c10 c11 l0
    simp only [laneShiftKey, stepInExponent, stepInSign, termValue, stepQ, limbs, colStep,
      colLaneTerm, termColsAt, colLaneAnchor, colLaneLive, Nat.reduceMul, Nat.reduceAdd,
      Nat.reduceDiv, ↓reduceIte]
    refine ⟨by linear_combination c0, by linear_combination c1, by linear_combination c2,
      by linear_combination c3, by linear_combination c4, by linear_combination c5,
      by linear_combination c6, by linear_combination c7, by linear_combination c8,
      by linear_combination c9, by linear_combination c10, by linear_combination c11, l0⟩
  · have c0 := hc 110 (by norm_num) (by norm_num)
    have c1 := hc 111 (by norm_num) (by norm_num)
    have c2 := hc 112 (by norm_num) (by norm_num)
    have c3 := hc 113 (by norm_num) (by norm_num)
    have c4 := hc 114 (by norm_num) (by norm_num)
    have c5 := hc 115 (by norm_num) (by norm_num)
    have c6 := hc 124 (by norm_num) (by norm_num)
    have c7 := hc 125 (by norm_num) (by norm_num)
    have c8 := hc 126 (by norm_num) (by norm_num)
    have c9 := hc 127 (by norm_num) (by norm_num)
    have c10 := hc 128 (by norm_num) (by norm_num)
    have c11 := hc 129 (by norm_num) (by norm_num)
    have l0 := hL 93 (by unfold Air.numLookups; omega)
    simp only [Air.constraint_at_110, Air.constraint_at_111, Air.constraint_at_112,
      Air.constraint_at_113, Air.constraint_at_114, Air.constraint_at_115, Air.constraint_at_124,
      Air.constraint_at_125, Air.constraint_at_126, Air.constraint_at_127, Air.constraint_at_128,
      Air.constraint_at_129, Air.lookup_at_93,
      Air.constraint_110, Air.constraint_111, Air.constraint_112,
      Air.constraint_113, Air.constraint_114, Air.constraint_115, Air.constraint_124,
      Air.constraint_125, Air.constraint_126, Air.constraint_127, Air.constraint_128,
      Air.constraint_129, Air.lookup_93, Air.Lookup.Holds, InTable, forall_const]
      at c0 c1 c2 c3 c4 c5 c6 c7 c8 c9 c10 c11 l0
    simp only [laneShiftKey, stepInExponent, stepInSign, termValue, stepQ, limbs, colStep,
      colLaneTerm, termColsAt, colLaneAnchor, colLaneLive, Nat.reduceMul, Nat.reduceAdd,
      Nat.reduceDiv, one_ne_zero, ↓reduceIte]
    refine ⟨by linear_combination c0, by linear_combination c1, by linear_combination c2,
      by linear_combination c3, by linear_combination c4, by linear_combination c5,
      by linear_combination c6, by linear_combination c7, by linear_combination c8,
      by linear_combination c9, by linear_combination c10, by linear_combination c11, l0⟩

/-- The lane sum of a represented lane is at most `8·3600` in magnitude. -/
theorem lane_sum_bound (A : ℕ → ℤ) (hA : ∀ j < 8, |A j| ≤ 3600) :
    -28800 ≤ ∑ j ∈ Finset.range 8, A j ∧ ∑ j ∈ Finset.range 8, A j ≤ 28800 := by
  have a0 := abs_le.1 (hA 0 (by norm_num))
  have a1 := abs_le.1 (hA 1 (by norm_num))
  have a2 := abs_le.1 (hA 2 (by norm_num))
  have a3 := abs_le.1 (hA 3 (by norm_num))
  have a4 := abs_le.1 (hA 4 (by norm_num))
  have a5 := abs_le.1 (hA 5 (by norm_num))
  have a6 := abs_le.1 (hA 6 (by norm_num))
  have a7 := abs_le.1 (hA 7 (by norm_num))
  simp only [Finset.sum_range_succ, Finset.sum_range_zero]
  constructor <;> omega

theorem bit_of_mul {x : Fp} (h : x * (x - 1) = 0) : x = 0 ∨ x = 1 := by
  rcases mul_eq_zero.1 h with h0 | h1
  · exact Or.inl h0
  · exact Or.inr (by linear_combination h1)

/-- **One step is sound.** On a row satisfying its every-row constraints and lookups, if the two
lanes of step `s` hold the specification's lane states and the step's input triple represents
the accumulator word `acc`, then the output triple represents `Spec.stepCore acc La Lb`, and the
zero flag is a bit that is 1 exactly when the result is `+0`. -/
theorem step_sound (lv nv pi : Row Fp) (hC : RowConstraints lv nv pi) (hL : RowLookups lv nv pi)
    (s : ℕ) (hs : s < 2) (La Lb : Spec.Lane)
    (hLa : LaneRep lv (2 * s) La) (hLb : LaneRep lv (2 * s + 1) Lb)
    (acc : ℕ) (hacc : AccRep (stepInSign lv s) (stepInExponent lv s) (stepInSignificand lv s) acc) :
    AccRep (lv (colStep s).outSign) (lv (colStep s).outExponent) (lv (colStep s).outSignificand)
        (Spec.stepCore acc La Lb)
      ∧ (lv (colStep s).sumIsZero = 0 ∨ lv (colStep s).sumIsZero = 1)
      ∧ (lv (colStep s).sumIsZero = 1 ↔ Spec.stepCore acc La Lb = 0) := by
  have hc : ∀ i, 54 ≤ i → i < 130 → Air.constraint i lv nv pi = 0 := fun i h1 h2 =>
    hC i (by unfold Air.numConstraints; omega) (kind_lanes_steps i h1 h2)
  have hl : ∀ i, i < 154 → (Air.lookup i lv nv pi).Holds := fun i h =>
    hL i (by unfold Air.numLookups; omega)
  obtain ⟨f6, f7, fsg, fz, fzabs, fzsg, f11e, f11m, f11s, fze, fzm, fzs, nG, hnG, hG⟩ :=
    step_row_facts lv nv pi hC hL s hs
  -- MT4 on both lanes.
  obtain ⟨hXa, hXar, hXa0, A, hA, hAS⟩ := hLa
  obtain ⟨hXb, hXbr, hXb0, B, hB, hBS⟩ := hLb
  obtain ⟨da, Ya, ra, ba, hda, hka, hYa, -, -, hIa, hSa, hra, hba, hYas, -⟩ :=
    mt4_lane_term lv nv pi (2 * s) (by omega)
      (hc _ (by unfold mt4Index; omega) (by unfold mt4Index; omega))
      (hc _ (by unfold mt4Index; omega) (by unfold mt4Index; omega))
      (hl _ (by unfold laneShiftLookupIndex; omega))
      (fun k hk => hl _ (by unfold laneTermRangeLookupIndex; omega)) A hA
  obtain ⟨db, Yb, rb, bb, hdb, hkb, hYb, -, -, hIb, hSb, hrb, hbb, hYbs, -⟩ :=
    mt4_lane_term lv nv pi (2 * s + 1) (by omega)
      (hc _ (by unfold mt4Index; omega) (by unfold mt4Index; omega))
      (hc _ (by unfold mt4Index; omega) (by unfold mt4Index; omega))
      (hl _ (by unfold laneShiftLookupIndex; omega))
      (fun k hk => hl _ (by unfold laneTermRangeLookupIndex; omega)) B hB
  rw [hAS] at hYas
  rw [hBS] at hYbs
  -- The destination as naturals.
  obtain ⟨sN, deN, D, hsN, hdeN, hDlt, hsF, hdeF, hDF, hcase⟩ : ∃ sN deN D : ℕ,
      sN ≤ 1 ∧ deN ≤ 254 ∧ D < 2 ^ 24 ∧ stepInSign lv s = (sN : Fp)
        ∧ stepInExponent lv s = (deN : Fp) ∧ stepInSignificand lv s = (D : Fp)
        ∧ ((deN = 0 ∧ D = 0 ∧ sN = 0 ∧ acc = 0)
          ∨ (86 ≤ deN ∧ 2 ^ 23 ≤ D ∧ acc = sN * 2 ^ 31 + deN * 2 ^ 23 + (D - 2 ^ 23))) := by
    rcases hacc with ⟨h1, h2, h3, h4⟩ | ⟨s', R, m, h1, h2, h3, h4, h5, h6, h7, h8, h9⟩
    · exact ⟨0, 0, 0, by norm_num, by norm_num, by norm_num, by simp [h1], by simp [h2],
        by simp [h3], Or.inl ⟨rfl, rfl, rfl, h4⟩⟩
    · exact ⟨s', R, m, h1, h3, h5, h6, h7, h8, Or.inr ⟨h2, h4, h9⟩⟩
  -- MT5.
  obtain ⟨dd, hdd, hkd, hW⟩ := mt5_acc_term lv nv pi s hs
    (hc _ (by unfold mt5Index; omega) (by unfold mt5Index; omega))
    (hc _ (by unfold mt5Index; omega) (by unfold mt5Index; omega))
    (hl _ (by unfold accShiftLookupIndex; omega))
    (fun k hk => hl _ (by unfold accTermRangeLookupIndex; omega)) D hDlt hDF
  -- MT6: the common exponent is the natural `Xn = max(X_a, X_b, de)`.
  have hka' : laneShiftKey lv (2 * s) = lv (colStep s).commonExponent - (La.X : Fp) := by
    rw [← hXa]; simp only [laneShiftKey]; rw [show 2 * s / 2 = s by omega]; ring
  have hkb' : laneShiftKey lv (2 * s + 1) = lv (colStep s).commonExponent - (Lb.X : Fp) := by
    rw [← hXb]; simp only [laneShiftKey]; rw [show (2 * s + 1) / 2 = s by omega]; ring
  have hXF : lv (colStep s).commonExponent = ((La.X + da : ℕ) : Fp) := by
    push_cast; linear_combination hka'.symm.trans hka
  have eb : Lb.X + db = La.X + da := by
    apply nat_eq_of_cast_eq _ (by omega) (by omega)
    rw [← hXF]; push_cast; linear_combination -(hkb'.symm.trans hkb)
  have ed : deN + dd = La.X + da := by
    apply nat_eq_of_cast_eq _ (by omega) (by omega)
    rw [← hXF]; push_cast; rw [hdeF] at hkd; linear_combination -hkd
  have h6 : da = 0 ∨ db = 0 ∨ dd = 0 := by
    rw [hka, hkb, hkd] at f6
    rcases mul_eq_zero.1 f6 with h | h
    · rcases mul_eq_zero.1 h with h | h
      · left; exact nat_eq_of_cast_eq (b := 0) (by simpa using h) (by omega) (by omega)
      · right; left; exact nat_eq_of_cast_eq (b := 0) (by simpa using h) (by omega) (by omega)
    · right; right; exact nat_eq_of_cast_eq (b := 0) (by simpa using h) (by omega) (by omega)
  obtain ⟨Xn, hXn⟩ : ∃ Xn, Xn = La.X + da := ⟨_, rfl⟩
  rw [← hXn] at hXF eb ed
  have hXmax : max (max La.X Lb.X) deN = Xn := by omega
  -- The spec, in terms of these quantities.
  have hspec := stepCore_eval acc La Lb sN deN D Xn da db dd
    (by rcases hcase with ⟨h1, -, -, h4⟩ | ⟨-, -, h4⟩
        · rw [h4, h1]; exact word_fields_zero.1
        · rw [h4]; exact (word_fields sN deN (D - 2 ^ 23) (by omega) (by omega)).1)
    (by rcases hcase with ⟨h1, h2, -, -⟩ | ⟨h1, h2, h4⟩
        · simp [h1, h2]
        · rw [h4, (word_fields sN deN (D - 2 ^ 23) (by omega) (by omega)).2.1]
          simp only [show deN ≠ 0 by omega, ↓reduceIte]; omega)
    (by rcases hcase with ⟨-, -, h3, h4⟩ | ⟨-, -, h4⟩
        · rw [h4, h3]; exact word_fields_zero.2.2
        · rw [h4]; exact (word_fields sN deN (D - 2 ^ 23) (by omega) (by omega)).2.2)
    (by intro h; rcases hcase with ⟨-, -, h3, -⟩ | ⟨h1, -, -⟩ <;> omega) hsN hXmax
    (by omega) (by omega) (by omega)
  rw [← hYas, ← hYbs] at hspec
  -- MT7: the signed sum `V` as an integer.
  obtain ⟨W, hWdef⟩ : ∃ W : ℕ, W = specAccTerm D dd := ⟨_, rfl⟩
  have hWle : W ≤ 2 ^ 24 := hWdef ▸ specAccTerm_le D hDlt dd
  rw [← hWdef] at hspec hW
  obtain ⟨V, hVdef⟩ : ∃ V : ℤ, V = Ya + Yb + (1 - 2 * (sN : ℤ)) * W := ⟨_, rfl⟩
  rw [← hVdef] at hspec
  have hBa := term_value_bound _ _ _ _ _ 235929600 (by norm_num)
    (by have := lane_sum_bound A (fun j hj => (hA j hj).1); constructor <;> omega)
    (one_le_pow₀ (by norm_num)) hIa hra hba hSa
  have hBb := term_value_bound _ _ _ _ _ 235929600 (by norm_num)
    (by have := lane_sum_bound B (fun j hj => (hB j hj).1); constructor <;> omega)
    (one_le_pow₀ (by norm_num)) hIb hrb hbb hSb
  have hVb : -536870912 < V ∧ V < 536870912 := by
    rcases (show sN = 0 ∨ sN = 1 by omega) with h | h <;> subst h <;> constructor <;> push_cast at hVdef <;> omega
  have hVF : termValue lv (colLaneTerm (2 * s)) + termValue lv (colLaneTerm (2 * s + 1))
      + (1 - 2 * stepInSign lv s) * termValue lv (colStep s).accTerm = (V : Fp) := by
    rw [hYa, hYb, hW, hsF, hVdef]; push_cast; ring
  rw [hVF] at f7
  have hz := bit_of_mul fz
  rcases hz with hz | hz
  · -- Nonzero path: MT8 to MT10 and the output mux.
    obtain ⟨sg, hsg1, hsgF⟩ : ∃ sg : ℕ, sg ≤ 1 ∧ lv (colStep s).sumSign = (sg : Fp) := by
      rcases bit_of_mul fsg with h | h
      · exact ⟨0, by norm_num, by simp [h]⟩
      · exact ⟨1, le_refl _, by simp [h]⟩
    obtain ⟨v, hvdef⟩ : ∃ v : ℤ, v = (1 - 2 * (sg : ℤ)) * V := ⟨_, rfl⟩
    have hvb : |v| < 2 ^ 29 := by
      rw [abs_lt]
      rcases (show sg = 0 ∨ sg = 1 by omega) with h | h <;> subst h <;> push_cast at hvdef <;>
        constructor <;> omega
    have hsum : lv (colStep s).sumAbs = (v : Fp) := by rw [f7, hsgF, hvdef]; push_cast; ring
    obtain ⟨hvpos, -, hsig, hexp⟩ := mt8to10_final_rounding lv nv pi s hs hz
      (hc _ (by unfold mt8Index; omega) (by unfold mt8Index; omega))
      (hc _ (by unfold mt8Index; omega) (by unfold mt8Index; omega))
      (hc _ (by unfold mt8Index; omega) (by unfold mt8Index; omega))
      (hc _ (by unfold mt8Index; omega) (by unfold mt8Index; omega))
      (hc _ (by unfold mt8Index; omega) (by unfold mt8Index; omega))
      (hc _ (by unfold mt8Index; omega) (by unfold mt8Index; omega))
      (hl _ (by unfold stepLookupIndex; omega)) (hl _ (by unfold stepLookupIndex; omega))
      (hl _ (by unfold stepLookupIndex; omega)) (hl _ (by unfold stepLookupIndex; omega))
      (hl _ (by unfold stepLookupIndex; omega)) (hl _ (by unfold stepLookupIndex; omega))
      (hl _ (by unfold stepLookupIndex; omega)) v hvb hsum
    have hsgV : (if V < 0 then 1 else 0) = sg := by
      rcases (show sg = 0 ∨ sg = 1 by omega) with h | h <;> subst h <;> push_cast at hvdef <;>
        split_ifs <;> omega
    have hmg : v.toNat = V.natAbs := by
      rcases (show sg = 0 ∨ sg = 1 by omega) with h | h <;> subst h <;> push_cast at hvdef <;> omega
    rw [hmg] at hsig hexp
    have hV0 : V ≠ 0 := by
      rintro rfl; simp at hvdef; omega
    obtain ⟨hF1, hF2, hO1, hO2⟩ := specF_range V.natAbs (by omega) (by rw [abs_lt] at hvb; omega)
    have hT0 : (0 : ℤ) ≤ (specT V.natAbs : ℤ) := by positivity
    rw [hz, sub_zero, one_mul] at f11e f11m f11s
    obtain ⟨Rz, hRz⟩ : ∃ Rz : ℤ, Rz = (Xn : ℤ) + specExponentOffset V.natAbs := ⟨_, rfl⟩
    have hEF : lv (colStep s).outExponent = (Rz : Fp) := by
      rw [hRz]; push_cast; linear_combination f11e + hexp + hXF
    -- The exponent guard: `R ≤ 254`.
    have hR254 : Rz ≤ 254 := by
      have : (254 : ℤ) - Rz = nG := by
        apply int_eq_of_cast_eq
        · push_cast; rw [← hG, hEF]
        · rw [abs_lt]; constructor <;> omega
      omega
    -- `R ≥ 86`: a live lane puts `X ≥ 109`; otherwise the step only rescales the destination.
    have hR86 : 86 ≤ Rz := by
      by_cases hlive : 109 ≤ La.X ∨ 109 ≤ Lb.X
      · omega
      · have ha0 : La.X = 0 := by omega
        have hb0 : Lb.X = 0 := by omega
        have hYa0 : Ya = 0 := by rw [hYas, hXa0 ha0, specLaneTerm_zero]
        have hYb0 : Yb = 0 := by rw [hYbs, hXb0 hb0, specLaneTerm_zero]
        have hdd0 : dd = 0 := by omega
        rw [hdd0, specAccTerm_zero_shift] at hWdef
        rcases hcase with ⟨h1, h2, -, -⟩ | ⟨h1, h2, -⟩
        · exfalso
          apply hV0
          rw [hVdef, hYa0, hYb0, hWdef, h2]; simp
        · have hnat : V.natAbs = D := by
            rcases (show sN = 0 ∨ sN = 1 by omega) with h | h <;> subst h <;>
              push_cast at hVdef <;> omega
          rw [hnat, (spec_normal D h2 hDlt).2.2] at hRz
          omega
    have htail : Spec.stepCore acc La Lb
        = sg * 2 ^ 31 + Rz.toNat * 2 ^ 23 + (specF V.natAbs - 2 ^ 23) := by
      rw [hspec]
      unfold stepTail
      simp only [show Xn ≠ 0 by omega, hV0, hsgV, ← hRz, show ¬ Rz ≤ 0 by omega,
        show ¬ 255 ≤ Rz by omega, ↓reduceIte]
      exact word_or_eq_add sg Rz.toNat _ (by omega) (by omega)
    refine ⟨Or.inr ⟨sg, Rz.toNat, specF V.natAbs, hsg1, by omega, by omega, hF1, hF2, ?_, ?_, ?_,
      htail⟩, Or.inl hz, ?_⟩
    · linear_combination f11s + hsgF
    · rw [hEF]
      have : ((Rz.toNat : ℕ) : ℤ) = Rz := Int.toNat_of_nonneg (by omega)
      rw [← this]
      simp
    · linear_combination f11m + hsig
    · rw [hz, htail]
      constructor
      · intro h; exact absurd h zero_ne_one
      · intro h; omega
  · -- Zero path: `V = 0` and the output is `+0`.
    rw [hz, one_mul] at fzabs fzsg fze fzm fzs
    rw [fzabs, fzsg] at f7
    have hV0 : V = 0 := int_eq_zero_of_cast_eq_zero (by linear_combination -f7)
      (by rw [abs_lt]; constructor <;> omega)
    have h0 : Spec.stepCore acc La Lb = 0 := by
      rw [hspec, hV0]; unfold stepTail; simp
    refine ⟨Or.inl ⟨fzs, fze, fzm, h0⟩, Or.inr hz, ?_⟩
    simp [hz, h0]

end TensixFormal
