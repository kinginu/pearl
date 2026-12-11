import TensixFormal.Spec
import TensixFormal.MT5

/-!
# Arithmetic and bit-level facts the step composition uses

Reading the fields of an FP32 word as `STEP` does, writing the output word, and the ranges of
the specification's normalisation (`specT`, `specF`, `specExponentOffset`).
-/

namespace TensixFormal

/-- `STEP`'s reading of `Dst` on the word `s·2^31 + R·2^23 + f`. -/
theorem word_fields (s R f : ℕ) (hR : R < 256) (hf : f < 2 ^ 23) :
    ((s * 2 ^ 31 + R * 2 ^ 23 + f) >>> 23) &&& 0xFF = R
      ∧ (s * 2 ^ 31 + R * 2 ^ 23 + f) &&& 0x7FFFFF = f
      ∧ (s * 2 ^ 31 + R * 2 ^ 23 + f) >>> 31 = s := by
  have h255 : (0xFF : ℕ) = 2 ^ 8 - 1 := by norm_num
  have h7F : (0x7FFFFF : ℕ) = 2 ^ 23 - 1 := by norm_num
  rw [h255, h7F, Nat.and_two_pow_sub_one_eq_mod, Nat.and_two_pow_sub_one_eq_mod,
    Nat.shiftRight_eq_div_pow, Nat.shiftRight_eq_div_pow]
  norm_num
  omega

theorem word_fields_zero : ((0 : ℕ) >>> 23) &&& 0xFF = 0 ∧ (0 : ℕ) &&& 0x7FFFFF = 0
    ∧ (0 : ℕ) >>> 31 = 0 := by decide

/-- `STEP`'s output word is the sum of its fields. -/
theorem word_or_eq_add (s R f : ℕ) (hR : R < 256) (hf : f < 2 ^ 23) :
    s <<< 31 ||| R <<< 23 ||| f = s * 2 ^ 31 + R * 2 ^ 23 + f := by
  rw [Nat.or_assoc, ← Nat.shiftLeft_add_eq_or_of_lt hf]
  have h2 : R <<< 23 + f < 2 ^ 31 := by rw [Nat.shiftLeft_eq]; omega
  rw [← Nat.shiftLeft_add_eq_or_of_lt h2, Nat.shiftLeft_eq, Nat.shiftLeft_eq]
  ring

theorem specLaneTerm_zero (d : ℕ) : specLaneTerm 0 d = 0 := by
  unfold specLaneTerm
  split_ifs with h
  · simp
  · have hk : 0 < min d 31 := Nat.pos_of_ne_zero h
    rw [zero_mul, zero_add]
    apply Int.ediv_eq_zero_of_lt (by positivity)
    exact pow_lt_pow_right₀ (by norm_num) (by omega)

theorem specAccTerm_zero_shift (D : ℕ) : specAccTerm D 0 = D := by simp [specAccTerm]

theorem specAccTerm_zero (d : ℕ) : specAccTerm 0 d = 0 := by
  unfold specAccTerm
  split_ifs with h
  · rfl
  · rw [zero_add]
    exact Nat.div_eq_of_lt (Nat.pow_lt_pow_right (by norm_num) (by omega))

/-- The bit length bracket of a magnitude `0 < mg < 2^29`. -/
theorem specT_bracket (mg : ℕ) (h0 : 0 < mg) (h1 : mg < 2 ^ 29) :
    specT mg ≤ 28 ∧ 2 ^ specT mg ≤ mg ∧ mg < 2 ^ (specT mg + 1) := by
  unfold specT
  refine ⟨?_, Nat.pow_log_le_self 2 (by omega), Nat.lt_pow_succ_log_self (by norm_num) mg⟩
  have := Nat.log_lt_of_lt_pow (b := 2) (by omega) h1
  omega

/-- The normalised significand of a nonzero magnitude below `2^29` is a 24-bit normal
significand, and the exponent offset is in `[t − 23, t − 22]` with `t ≤ 28`. -/
theorem specF_range (mg : ℕ) (h0 : 0 < mg) (h1 : mg < 2 ^ 29) :
    2 ^ 23 ≤ specF mg ∧ specF mg < 2 ^ 24
      ∧ (specT mg : ℤ) - 23 ≤ specExponentOffset mg ∧ specExponentOffset mg ≤ 6 := by
  obtain ⟨ht, hlo, hhi⟩ := specT_bracket mg h0 h1
  unfold specF specExponentOffset specF0
  generalize specT mg = t at ht hlo hhi ⊢
  interval_cases t <;> norm_num at hlo hhi ⊢ <;> split_ifs <;> omega

/-- A normal 24-bit significand is its own normalisation, with exponent offset 0. -/
theorem spec_normal (m : ℕ) (h0 : 2 ^ 23 ≤ m) (h1 : m < 2 ^ 24) :
    specT m = 23 ∧ specF m = m ∧ specExponentOffset m = 0 := by
  have ht : specT m = 23 := by
    unfold specT
    rw [Nat.log_eq_iff (by norm_num)]
    exact ⟨h0, h1⟩
  unfold specF specExponentOffset specF0
  rw [ht]
  norm_num
  omega

/-- A term value is bounded by its input: `2x + P = 2P·Y + r` with `0 ≤ r < 2P`, `P ≥ 1`. -/
theorem term_value_bound (x Y r b P B : ℤ) (hB : 0 ≤ B) (hx : -B ≤ x ∧ x ≤ B) (hP : 1 ≤ P)
    (h : 2 * x + P = 2 * P * Y + r) (hr : 0 ≤ r) (hb : 0 ≤ b) (hs : r + b + 1 = 2 * P) :
    -B ≤ Y ∧ Y ≤ B := by
  constructor
  · by_contra hc
    rw [not_le] at hc
    have h1 : P * Y ≤ P * (-B - 1) := mul_le_mul_of_nonneg_left (by omega) (by omega)
    nlinarith [mul_nonneg (by omega : (0 : ℤ) ≤ P - 1) hB]
  · by_contra hc
    rw [not_le] at hc
    have h1 : P * (B + 1) ≤ P * Y := mul_le_mul_of_nonneg_left (by omega) (by omega)
    nlinarith [mul_nonneg (by omega : (0 : ℤ) ≤ P - 1) hB]

/-- The part of `STEP` after `X` and `V` are formed. -/
def stepTail (X : ℕ) (V : ℤ) : ℕ :=
  if X = 0 then 0x00000000
  else if V = 0 then 0x00000000
  else
    let sgn : ℕ := if V < 0 then 1 else 0
    let R : ℤ := (X : ℤ) + specExponentOffset V.natAbs
    if R ≤ 0 then 0x00000000
    else if 255 ≤ R then sgn <<< 31 ||| 0x7F800000
    else sgn <<< 31 ||| R.toNat <<< 23 ||| (specF V.natAbs - 2 ^ 23)

/-- `STEP` in terms of the decoded destination `(ds, de, D)`, the common exponent and the
three shifts. -/
theorem stepCore_eval (acc : ℕ) (La Lb : Spec.Lane) (sN deN D Xn da db dd : ℕ)
    (hde : (acc >>> 23) &&& 0xFF = deN)
    (hD : (if deN = 0 then 0 else 2 ^ 23 + (acc &&& 0x7FFFFF)) = D)
    (hds : acc >>> 31 = sN) (hs0 : deN = 0 → sN = 0) (hs1 : sN ≤ 1)
    (hX : max (max La.X Lb.X) deN = Xn)
    (hda : Xn - La.X = da) (hdb : Xn - Lb.X = db) (hdd : Xn - deN = dd) :
    Spec.stepCore acc La Lb
      = stepTail Xn (specLaneTerm La.S da + specLaneTerm Lb.S db
          + (1 - 2 * (sN : ℤ)) * (specAccTerm D dd : ℤ)) := by
  have hW : ∀ W : ℤ, (if sN = 1 ∧ deN ≠ 0 then -W else W) = (1 - 2 * (sN : ℤ)) * W := by
    intro W
    rcases Nat.eq_zero_or_pos deN with h | h
    · simp [h, hs0 h]
    · interval_cases sN <;> simp [show deN ≠ 0 by omega]
  simp only [Spec.stepCore, stepTail, hde, hds, hX, hda, hdb, hdd, hW]
  rw [hD]
  rfl

end TensixFormal
