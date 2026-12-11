import TensixFormal.Field
import TensixFormal.Spec

/-!
# MT4, the arithmetic core

The lane-term gadget on bare field elements: the two identities of `eval_term` and the six
range-checked limb expressions determine `Y`, `r'` and the slack as integers, with no
wrap-around, and `Y` is the specification's `U_L`.
-/

namespace TensixFormal

/-- The rounding the AIR performs equals the specification's, including the cap: the table
shifts by `min(d, 29)`, the specification by `min(d, 31)`, and they agree for `|x| < 2^28`. -/
theorem round_eq_spec (S : ℤ) (hS : -28800 ≤ S ∧ S ≤ 28800) (d : ℕ) :
    (2 * (S * 2 ^ 13) + 2 ^ (min d 29)) / (2 * 2 ^ (min d 29)) = specLaneTerm S d := by
  unfold specLaneTerm
  rcases Nat.eq_zero_or_pos d with rfl | hpos
  · simp
    omega
  · rcases Nat.lt_or_ge d 30 with hlt | hge
    · have h29 : min d 29 = d := by omega
      have h31 : min d 31 = d := by omega
      simp only [h29, h31, show d ≠ 0 by omega, ↓reduceIte]
      obtain ⟨k, rfl⟩ : ∃ k, d = k + 1 := ⟨d - 1, by omega⟩
      have hk : (0 : ℤ) < 2 ^ k := by positivity
      simp only [Nat.add_sub_cancel]
      rw [show (2 : ℤ) ^ (k + 1) = 2 ^ k * 2 from pow_succ 2 k]
      have e1 : 2 * (S * 2 ^ 13) + 2 ^ k * 2 = 2 * (S * 2 ^ 13 + 2 ^ k) := by ring
      rw [e1, Int.mul_ediv_mul_of_pos _ _ (by norm_num : (0 : ℤ) < 2)]
    · have h29 : min d 29 = 29 := by omega
      rw [h29]
      rcases Nat.lt_or_ge d 31 with hlt | hge'
      · have h31 : min d 31 = 30 := by omega
        rw [h31]
        norm_num
        omega
      · have h31 : min d 31 = 31 := by omega
        rw [h31]
        norm_num
        omega

/-- The lane-term gadget over bare field elements.

`P` is the TENSIXSHIFT value for key `d`; `x` is the image of `S·2^13` with `|S| ≤ 28800`; the
low limbs are 16-bit; the high limbs are range-checked only after scaling by 8 or 4, so they
need not be small themselves. -/
theorem laneTerm_core
    (P vlo vhi rlo rhi blo bhi x : Fp) (S : ℤ) (d : ℕ)
    (hS : -28800 ≤ S ∧ S ≤ 28800) (hx : x = ((S * 2 ^ 13 : ℤ) : Fp))
    (hP : P = ((2 ^ (min d 29) : ℕ) : Fp))
    (hvlo : ∃ n : ℕ, n < 65536 ∧ vlo = (n : Fp))
    (hvhi : ∃ n : ℕ, n < 65536 ∧ 8 * vhi = (n : Fp))
    (hrlo : ∃ n : ℕ, n < 65536 ∧ rlo = (n : Fp))
    (hrhi : ∃ n : ℕ, n < 65536 ∧ 4 * rhi = (n : Fp))
    (hblo : ∃ n : ℕ, n < 65536 ∧ blo = (n : Fp))
    (hbhi : ∃ n : ℕ, n < 65536 ∧ 4 * bhi = (n : Fp))
    (hId : (x + x + P) - ((P + P) * ((vhi * 65536 + vlo) - 268435456) + (rhi * 65536 + rlo)) = 0)
    (hSl : ((rhi * 65536 + rlo) + (bhi * 65536 + blo) + 1) - (P + P) = 0) :
    ∃ Y r b : ℤ,
      (vhi * 65536 + vlo) - 268435456 = (Y : Fp) ∧ rhi * 65536 + rlo = (r : Fp)
        ∧ bhi * 65536 + blo = (b : Fp)
        ∧ 2 * (S * 2 ^ 13) + 2 ^ (min d 29) = 2 * 2 ^ (min d 29) * Y + r
        ∧ r + b + 1 = 2 * 2 ^ (min d 29)
        ∧ 0 ≤ r ∧ 0 ≤ b
        ∧ Y = specLaneTerm S d
        ∧ r = (2 * (S * 2 ^ 13) + 2 ^ (min d 29)) % (2 * 2 ^ (min d 29)) := by
  obtain ⟨nv, hnv, rfl⟩ := hvlo
  obtain ⟨kv, hkv, hkv'⟩ := hvhi
  obtain ⟨nr, hnr, rfl⟩ := hrlo
  obtain ⟨kr, hkr, hkr'⟩ := hrhi
  obtain ⟨nb, hnb, rfl⟩ := hblo
  obtain ⟨kb, hkb, hkb'⟩ := hbhi
  -- The power of two as an integer atom with its range.
  obtain ⟨Pz, hPz⟩ : ∃ Pz : ℤ, Pz = 2 ^ (min d 29) := ⟨_, rfl⟩
  have hPz1 : 1 ≤ Pz := by rw [hPz]; exact one_le_pow₀ (by norm_num)
  have hPz2 : Pz ≤ 536870912 := by
    rw [hPz]
    calc (2 : ℤ) ^ (min d 29) ≤ 2 ^ 29 := pow_le_pow_right₀ (by norm_num) (by omega)
      _ = 536870912 := by norm_num
  have hPc : P = (Pz : Fp) := by rw [hP, hPz]; push_cast; rfl
  -- The recomposed values as integers.
  obtain ⟨Y, hY⟩ : ∃ Y : ℤ, Y = nv + 8192 * kv - 268435456 := ⟨_, rfl⟩
  obtain ⟨r, hr⟩ : ∃ r : ℤ, r = nr + 16384 * kr := ⟨_, rfl⟩
  obtain ⟨b, hb⟩ : ∃ b : ℤ, b = nb + 16384 * kb := ⟨_, rfl⟩
  have hYc : (vhi * 65536 + (nv : Fp)) - 268435456 = (Y : Fp) := by
    rw [hY]; push_cast; linear_combination 8192 * hkv'
  have hrc : rhi * 65536 + (nr : Fp) = (r : Fp) := by
    rw [hr]; push_cast; linear_combination 16384 * hkr'
  have hbc : bhi * 65536 + (nb : Fp) = (b : Fp) := by
    rw [hb]; push_cast; linear_combination 16384 * hkb'
  -- The slack identity over the integers.
  have hSlz : r + b + 1 = 2 * Pz := by
    apply int_eq_of_cast_eq
    · push_cast
      rw [← hrc, ← hbc, ← hPc]
      linear_combination hSl
    · rw [abs_lt]; constructor <;> omega
  -- The main identity over the integers.
  have hprod1 : Pz * Y ≤ 536870912 * 268500992 := by nlinarith
  have hprod2 : -(536870912 * 268435456) ≤ Pz * Y := by nlinarith
  have hIdz : 2 * (S * 2 ^ 13) + Pz = 2 * Pz * Y + r := by
    apply int_eq_of_cast_eq
    · push_cast
      rw [← hrc, ← hYc, ← hPc]
      have hx' : x = (S : Fp) * 8192 := by rw [hx]; push_cast; ring
      linear_combination hId - 2 * hx'
    · rw [abs_lt]; constructor <;> nlinarith
  have hr0 : 0 ≤ r := by omega
  have hb0 : 0 ≤ b := by omega
  have hdiv := (Int.ediv_emod_unique (a := 2 * (S * 2 ^ 13) + Pz) (b := 2 * Pz) (q := Y) (r := r)
    (by omega)).2 ⟨by linarith, hr0, by omega⟩
  refine ⟨Y, r, b, hYc, hrc, hbc, ?_, ?_, hr0, hb0, ?_, ?_⟩
  · rw [← hPz]; exact hIdz
  · rw [← hPz]; exact hSlz
  · rw [← round_eq_spec S hS d, ← hPz]; exact hdiv.1.symm
  · rw [← hPz]; exact hdiv.2.symm

end TensixFormal
