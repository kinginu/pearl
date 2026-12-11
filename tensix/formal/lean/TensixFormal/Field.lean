import Mathlib

/-!
# The Goldilocks field

`Fp = ZMod (2^64 - 2^32 + 1)`, a proof that the modulus is prime (Lucas test with witness 7),
and the no-wrap lemma every gadget proof uses: two integers whose images in the field agree
and that are closer than the modulus are equal.
-/

namespace TensixFormal

/-- The Goldilocks modulus `2^64 - 2^32 + 1`. -/
abbrev glP : ℕ := 18446744069414584321

theorem glP_eq : glP = 2 ^ 64 - 2 ^ 32 + 1 := by norm_num

/-- The field every trace cell lives in. -/
abbrev Fp : Type := ZMod glP

theorem glP_pred_factorisation : glP - 1 = 2 ^ 32 * 3 * 5 * 17 * 257 * 65537 := by norm_num

theorem glP_prime : Nat.Prime glP := by
  refine lucas_primality glP (7 : ZMod glP) ?_ ?_
  · reduce_mod_char
  · intro q hq hdvd
    have h65537 : Nat.Prime 65537 := by norm_num
    have h257 : Nat.Prime 257 := by norm_num
    have h17 : Nat.Prime 17 := by norm_num
    rw [glP_pred_factorisation] at hdvd
    have hcases : q = 2 ∨ q = 3 ∨ q = 5 ∨ q = 17 ∨ q = 257 ∨ q = 65537 := by
      rcases (Nat.Prime.dvd_mul hq).1 hdvd with h | h
      · rcases (Nat.Prime.dvd_mul hq).1 h with h | h
        · rcases (Nat.Prime.dvd_mul hq).1 h with h | h
          · rcases (Nat.Prime.dvd_mul hq).1 h with h | h
            · rcases (Nat.Prime.dvd_mul hq).1 h with h | h
              · left
                exact (Nat.prime_dvd_prime_iff_eq hq Nat.prime_two).1 (hq.dvd_of_dvd_pow h)
              · right; left
                exact (Nat.prime_dvd_prime_iff_eq hq Nat.prime_three).1 h
            · right; right; left
              exact (Nat.prime_dvd_prime_iff_eq hq Nat.prime_five).1 h
          · right; right; right; left
            exact (Nat.prime_dvd_prime_iff_eq hq h17).1 h
        · right; right; right; right; left
          exact (Nat.prime_dvd_prime_iff_eq hq h257).1 h
      · right; right; right; right; right
        exact (Nat.prime_dvd_prime_iff_eq hq h65537).1 h
    rcases hcases with rfl | rfl | rfl | rfl | rfl | rfl <;> reduce_mod_char <;> decide

instance : Fact (Nat.Prime glP) := ⟨glP_prime⟩

/-- No wrap-around: integers with equal images and distance below the modulus are equal. -/
theorem int_eq_of_cast_eq {a b : ℤ} (h : (a : Fp) = (b : Fp)) (hlt : |b - a| < 18446744069414584321) :
    a = b := by
  have hdvd : (glP : ℤ) ∣ b - a := (ZMod.intCast_eq_intCast_iff_dvd_sub a b glP).1 h
  have := Int.eq_zero_of_abs_lt_dvd hdvd hlt
  omega

/-- The same for an integer whose image is zero. -/
theorem int_eq_zero_of_cast_eq_zero {a : ℤ} (h : (a : Fp) = 0) (hlt : |a| < 18446744069414584321) : a = 0 := by
  have h' : ((0 : ℤ) : Fp) = (a : Fp) := by simpa using h.symm
  have := int_eq_of_cast_eq h' (by simpa using hlt)
  omega

end TensixFormal
