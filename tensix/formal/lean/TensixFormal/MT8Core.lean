import TensixFormal.Field
import TensixFormal.Spec

/-!
# MT8 to MT10, the arithmetic core

Normalisation to 24 bits, the round-up bit and the carry, on a row whose zero flag is 0:
first over the integers for a fixed table row (`round_int`), then over bare field elements
(`round_core`).
-/

namespace TensixFormal

/-- The integer content of MT8..MT10 for a WIDTH32 row `(w; T, L)`: the width is the bit length
of `v`, and the rounded significand and the exponent offset are the specification's. -/
theorem round_int (w : ℕ) (hw1 : 1 ≤ w) (hw2 : w ≤ 32) (n : ℕ) (Q m T L ru c : ℤ)
    (hT : T = 2 ^ (w - 24)) (hL : L = 2 ^ (24 - w))
    (heq : (n : ℤ) * L = Q * T + m)
    (hQ1 : 8388608 ≤ Q) (hQ2 : Q < 16777216) (hm0 : 0 ≤ m) (hm1 : m < T)
    (hru : (ru = 1 ∧ T ≤ 2 * m) ∨ (ru = 0 ∧ 2 * m < T))
    (hc : (c = 1 ∧ Q + ru = 16777216) ∨ (c = 0 ∧ Q + ru ≠ 16777216)) :
    w = specT n + 1 ∧ Q + ru - c * 8388608 = (specF n : ℤ)
      ∧ (w : ℤ) - 24 + c = specExponentOffset n := by
  -- The width is the bit length of `n`.
  have hb : 2 ^ (w - 1) ≤ n ∧ n < 2 ^ w := by
    interval_cases w <;> norm_num at hT hL ⊢ <;> subst hT hL <;> omega
  have hlog : specT n = w - 1 := by
    unfold specT
    have h0 : 0 < 2 ^ (w - 1) := by positivity
    rw [Nat.log_eq_iff (Or.inr ⟨by norm_num, by omega⟩)]
    exact ⟨hb.1, by rw [Nat.sub_add_cancel hw1]; exact hb.2⟩
  unfold specExponentOffset specF specF0
  rw [hlog]
  clear hlog hb
  interval_cases w <;> norm_num at hT hL ⊢ <;> subst hT hL <;> split_ifs <;> omega

/-- MT8..MT10 over bare field elements, on a row with zero flag 0.

`sumAbs` is the image of an integer `v` with `|v| < 2^29` (MT7 supplies `±V`; no sign is assumed
here). The conclusion includes `0 < v`: the gadget itself rules out the wrong sign and zero. -/
theorem round_core
    (sumAbs width trunc lift qlo qhi rem ru slack c inv : Fp) (v : ℤ)
    (hv : -536870912 < v ∧ v < 536870912) (hsum : sumAbs = (v : Fp))
    (hW : ∃ w : ℕ, 1 ≤ w ∧ w ≤ 32 ∧ width = (w : Fp) ∧ trunc = ((2 ^ (w - 24) : ℕ) : Fp)
      ∧ lift = ((2 ^ (24 - w) : ℕ) : Fp))
    (hqlo : ∃ n : ℕ, n < 65536 ∧ qlo = (n : Fp))
    (hqhi : ∃ n : ℕ, n < 65536 ∧ qhi = (n : Fp))
    (hqhis : ∃ n : ℕ, n < 65536 ∧ 512 * qhi - 65536 = (n : Fp))
    (hrem : ∃ n : ℕ, n < 65536 ∧ rem = (n : Fp))
    (hremb : ∃ n : ℕ, n < 65536 ∧ trunc - rem - 1 = (n : Fp))
    (hslack : ∃ n : ℕ, n < 65536 ∧ slack = (n : Fp))
    (h8 : sumAbs * lift - ((qhi * 65536 + qlo) * trunc + rem) = 0)
    (h9a : ru * ru - ru = 0)
    (h9c : slack - (ru - (1 - (ru + ru)) * (2 * rem - trunc) - 1) = 0)
    (h10a : c * c - c = 0)
    (h10c : c * (16777216 - ((qhi * 65536 + qlo) + ru)) = 0)
    (h10d : (1 - c) * ((16777216 - ((qhi * 65536 + qlo) + ru)) * inv - 1) = 0) :
    0 < v ∧ width = ((specT v.toNat + 1 : ℕ) : Fp)
      ∧ (qhi * 65536 + qlo) + ru - c * 8388608 = ((specF v.toNat : ℕ) : Fp)
      ∧ width - 24 + c = ((specExponentOffset v.toNat : ℤ) : Fp) := by
  obtain ⟨w, hw1, hw2, rfl, hTc, hLc⟩ := hW
  obtain ⟨a, ha, rfl⟩ := hqlo
  obtain ⟨h, hh, rfl⟩ := hqhi
  obtain ⟨n2, hn2, hqs⟩ := hqhis
  obtain ⟨m, hm, rfl⟩ := hrem
  obtain ⟨n3, hn3, hrb⟩ := hremb
  obtain ⟨sl, hsl, rfl⟩ := hslack
  subst hsum
  -- The table powers as integer atoms with their ranges.
  obtain ⟨T, hT⟩ : ∃ T : ℤ, T = 2 ^ (w - 24) := ⟨_, rfl⟩
  obtain ⟨L, hL⟩ : ∃ L : ℤ, L = 2 ^ (24 - w) := ⟨_, rfl⟩
  have hT1 : 1 ≤ T := by rw [hT]; exact one_le_pow₀ (by norm_num)
  have hT2 : T ≤ 256 := by
    rw [hT]
    calc (2 : ℤ) ^ (w - 24) ≤ 2 ^ 8 := pow_le_pow_right₀ (by norm_num) (by omega)
      _ = 256 := by norm_num
  have hL1 : 1 ≤ L := by rw [hL]; exact one_le_pow₀ (by norm_num)
  have hL2 : L ≤ 8388608 := by
    rw [hL]
    calc (2 : ℤ) ^ (24 - w) ≤ 2 ^ 23 := pow_le_pow_right₀ (by norm_num) (by omega)
      _ = 8388608 := by norm_num
  have hTc' : trunc = (T : Fp) := by rw [hTc, hT]; push_cast; rfl
  have hLc' : lift = (L : Fp) := by rw [hLc, hL]; push_cast; rfl
  subst hTc' hLc'
  -- The high limb is in [128, 255]: the unscaled and the scaled check together.
  have hqs' : 512 * (h : ℤ) - 65536 = n2 := by
    apply int_eq_of_cast_eq
    · push_cast; exact hqs
    · rw [abs_lt]; constructor <;> omega
  -- The remainder is below the truncation power.
  have hrb' : T - m - 1 = n3 := by
    apply int_eq_of_cast_eq
    · push_cast; exact hrb
    · rw [abs_lt]; constructor <;> omega
  obtain ⟨Q, hQ⟩ : ∃ Q : ℤ, Q = h * 65536 + a := ⟨_, rfl⟩
  have hQc : ((h : Fp) * 65536 + (a : Fp)) = (Q : Fp) := by rw [hQ]; push_cast; ring
  rw [hQc] at h8 h10c h10d ⊢
  -- MT8 over the integers.
  have hvL1 : v * L < 536870912 * 8388608 := by nlinarith
  have hvL2 : -(536870912 * 8388608) < v * L := by nlinarith
  have hQ1 : 8388608 ≤ Q := by omega
  have hQ2 : Q < 16777216 := by omega
  have hQT1 : Q * T ≤ 16777216 * 256 := by
    nlinarith [mul_nonneg (by omega : (0 : ℤ) ≤ 16777216 - Q) (by omega : (0 : ℤ) ≤ T)]
  have hQT0 : 0 ≤ Q * T := by positivity
  have h8z : v * L = Q * T + m := by
    apply int_eq_of_cast_eq
    · push_cast; linear_combination h8
    · rw [abs_lt]; constructor <;> omega
  have hvpos : 0 < v := by nlinarith
  -- MT9: the round-up bit.
  have hru : ru = 0 ∨ ru = 1 := by
    have : ru * (ru - 1) = 0 := by linear_combination h9a
    rcases mul_eq_zero.1 this with h0 | h1
    · exact Or.inl h0
    · exact Or.inr (by linear_combination h1)
  have hruz : ∃ ruz : ℤ, ru = (ruz : Fp) ∧ ((ruz = 1 ∧ T ≤ 2 * m) ∨ (ruz = 0 ∧ 2 * m < T)) := by
    rcases hru with rfl | rfl
    · refine ⟨0, by simp, Or.inr ⟨rfl, ?_⟩⟩
      have : T - 1 - 2 * m = sl := by
        apply int_eq_of_cast_eq
        · push_cast; linear_combination -h9c
        · rw [abs_lt]; constructor <;> omega
      omega
    · refine ⟨1, by simp, Or.inl ⟨rfl, ?_⟩⟩
      have : 2 * m - T = sl := by
        apply int_eq_of_cast_eq
        · push_cast; linear_combination -h9c
        · rw [abs_lt]; constructor <;> omega
      omega
  obtain ⟨ruz, rfl, hruz⟩ := hruz
  have hruz01 : ruz = 0 ∨ ruz = 1 := by omega
  -- MT10: the carry bit.
  have hc : c = 0 ∨ c = 1 := by
    have : c * (c - 1) = 0 := by linear_combination h10a
    rcases mul_eq_zero.1 this with h0 | h1
    · exact Or.inl h0
    · exact Or.inr (by linear_combination h1)
  have hcz : ∃ cz : ℤ, c = (cz : Fp)
      ∧ ((cz = 1 ∧ Q + ruz = 16777216) ∨ (cz = 0 ∧ Q + ruz ≠ 16777216)) := by
    rcases hc with rfl | rfl
    · refine ⟨0, by simp, Or.inr ⟨rfl, ?_⟩⟩
      intro hEq
      have hgap : (16777216 - ((Q : Fp) + (ruz : Fp))) = 0 := by
        have : ((Q + ruz : ℤ) : Fp) = ((16777216 : ℤ) : Fp) := by rw [hEq]
        push_cast at this
        linear_combination -this
      rw [hgap] at h10d
      norm_num at h10d
    · refine ⟨1, by simp, Or.inl ⟨rfl, ?_⟩⟩
      apply int_eq_of_cast_eq
      · push_cast; linear_combination -h10c
      · rw [abs_lt]; constructor <;> omega
  obtain ⟨cz, rfl, hcz⟩ := hcz
  -- The integer statement.
  obtain ⟨n, rfl⟩ : ∃ n : ℕ, v = (n : ℤ) := ⟨v.toNat, by omega⟩
  have key := round_int w hw1 hw2 n Q m T L ruz cz hT hL h8z (by omega) (by omega) (by omega)
    (by omega) hruz hcz
  refine ⟨hvpos, ?_, ?_, ?_⟩
  · simp only [Int.toNat_natCast]
    rw [← key.1]
  · simp only [Int.toNat_natCast]
    have := key.2.1
    have h' : ((Q + ruz - cz * 8388608 : ℤ) : Fp) = (((specF n : ℕ) : ℤ) : Fp) := by rw [this]
    push_cast at h'
    exact h'
  · simp only [Int.toNat_natCast]
    have := key.2.2
    have h' : (((w : ℤ) - 24 + cz : ℤ) : Fp) = ((specExponentOffset n : ℤ) : Fp) := by rw [this]
    push_cast at h'
    exact h'

end TensixFormal
