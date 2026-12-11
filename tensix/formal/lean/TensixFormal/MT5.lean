import TensixFormal.Model
import TensixFormal.Lookups
import TensixFormal.Field
import TensixFormal.Spec
import TensixFormal.Rep

/-!
# MT5: the accumulator term equals the specification's `W`

The same gadget as MT4 (`eval_term`), applied to the destination significand `D` instead of a
lane sum. `laneTerm_core` fixes its input to `S·2^13`; here the input is any `D ∈ [0, 2^24)`.
-/

namespace TensixFormal

open Air

/-- `W = D if n_d = 0, else floor((D + 2^(n_d−1)) / 2^n_d)`, `n_d = min(X − de, 31)`, as `STEP`
writes it; the argument `d` is `X − de`. -/
def specAccTerm (D d : ℕ) : ℕ :=
  if min d 31 = 0 then D else (D + 2 ^ (min d 31 - 1)) / 2 ^ (min d 31)

/-- The table's cap at 29 agrees with the specification's cap at 31 for `D < 2^24`. -/
theorem accRound_eq_spec (D : ℕ) (hD : D < 2 ^ 24) (d : ℕ) :
    (2 * (D : ℤ) + 2 ^ (min d 29)) / (2 * 2 ^ (min d 29)) = (specAccTerm D d : ℤ) := by
  unfold specAccTerm
  rcases Nat.eq_zero_or_pos d with rfl | hpos
  · simp
    omega
  · rcases Nat.lt_or_ge d 30 with hlt | hge
    · have h29 : min d 29 = d := by omega
      have h31 : min d 31 = d := by omega
      simp only [h29, h31, show d ≠ 0 by omega, ↓reduceIte]
      obtain ⟨k, rfl⟩ : ∃ k, d = k + 1 := ⟨d - 1, by omega⟩
      simp only [Nat.add_sub_cancel]
      push_cast
      rw [show (2 : ℤ) ^ (k + 1) = 2 ^ k * 2 from pow_succ 2 k]
      have e1 : 2 * (D : ℤ) + 2 ^ k * 2 = 2 * ((D : ℤ) + 2 ^ k) := by ring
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

theorem specAccTerm_le (D : ℕ) (hD : D < 2 ^ 24) (d : ℕ) : specAccTerm D d ≤ 2 ^ 24 := by
  have h := accRound_eq_spec D hD d
  have hP : (1 : ℤ) ≤ 2 ^ (min d 29) := one_le_pow₀ (by norm_num)
  have : (2 * (D : ℤ) + 2 ^ (min d 29)) / (2 * 2 ^ (min d 29)) ≤ 2 ^ 24 := by
    rw [Int.ediv_le_iff_le_mul (by positivity)]
    nlinarith
  omega

/-- The term gadget over bare field elements for an input `D ∈ [0, 2^24)` (MT5). -/
theorem accTerm_core
    (P vlo vhi rlo rhi blo bhi x : Fp) (D : ℕ) (d : ℕ)
    (hD : D < 2 ^ 24) (hx : x = (D : Fp))
    (hP : P = ((2 ^ (min d 29) : ℕ) : Fp))
    (hvlo : ∃ n : ℕ, n < 65536 ∧ vlo = (n : Fp))
    (hvhi : ∃ n : ℕ, n < 65536 ∧ 8 * vhi = (n : Fp))
    (hrlo : ∃ n : ℕ, n < 65536 ∧ rlo = (n : Fp))
    (hrhi : ∃ n : ℕ, n < 65536 ∧ 4 * rhi = (n : Fp))
    (hblo : ∃ n : ℕ, n < 65536 ∧ blo = (n : Fp))
    (hbhi : ∃ n : ℕ, n < 65536 ∧ 4 * bhi = (n : Fp))
    (hId : (x + x + P) - ((P + P) * ((vhi * 65536 + vlo) - 268435456) + (rhi * 65536 + rlo)) = 0)
    (hSl : ((rhi * 65536 + rlo) + (bhi * 65536 + blo) + 1) - (P + P) = 0) :
    (vhi * 65536 + vlo) - 268435456 = ((specAccTerm D d : ℕ) : Fp) := by
  obtain ⟨nv, hnv, rfl⟩ := hvlo
  obtain ⟨kv, hkv, hkv'⟩ := hvhi
  obtain ⟨nr, hnr, rfl⟩ := hrlo
  obtain ⟨kr, hkr, hkr'⟩ := hrhi
  obtain ⟨nb, hnb, rfl⟩ := hblo
  obtain ⟨kb, hkb, hkb'⟩ := hbhi
  obtain ⟨Pz, hPz⟩ : ∃ Pz : ℤ, Pz = 2 ^ (min d 29) := ⟨_, rfl⟩
  have hPz1 : 1 ≤ Pz := by rw [hPz]; exact one_le_pow₀ (by norm_num)
  have hPz2 : Pz ≤ 536870912 := by
    rw [hPz]
    calc (2 : ℤ) ^ (min d 29) ≤ 2 ^ 29 := pow_le_pow_right₀ (by norm_num) (by omega)
      _ = 536870912 := by norm_num
  have hPc : P = (Pz : Fp) := by rw [hP, hPz]; push_cast; rfl
  obtain ⟨Y, hY⟩ : ∃ Y : ℤ, Y = nv + 8192 * kv - 268435456 := ⟨_, rfl⟩
  obtain ⟨r, hr⟩ : ∃ r : ℤ, r = nr + 16384 * kr := ⟨_, rfl⟩
  obtain ⟨b, hb⟩ : ∃ b : ℤ, b = nb + 16384 * kb := ⟨_, rfl⟩
  have hYc : (vhi * 65536 + (nv : Fp)) - 268435456 = (Y : Fp) := by
    rw [hY]; push_cast; linear_combination 8192 * hkv'
  have hrc : rhi * 65536 + (nr : Fp) = (r : Fp) := by
    rw [hr]; push_cast; linear_combination 16384 * hkr'
  have hbc : bhi * 65536 + (nb : Fp) = (b : Fp) := by
    rw [hb]; push_cast; linear_combination 16384 * hkb'
  have hSlz : r + b + 1 = 2 * Pz := by
    apply int_eq_of_cast_eq
    · push_cast
      rw [← hrc, ← hbc, ← hPc]
      linear_combination hSl
    · rw [abs_lt]; constructor <;> omega
  have hprod1 : Pz * Y ≤ 536870912 * 268500992 := by nlinarith
  have hprod2 : -(536870912 * 268435456) ≤ Pz * Y := by nlinarith
  have hIdz : 2 * (D : ℤ) + Pz = 2 * Pz * Y + r := by
    apply int_eq_of_cast_eq
    · push_cast
      rw [← hrc, ← hYc, ← hPc, ← hx]
      linear_combination hId
    · rw [abs_lt]; constructor <;> nlinarith
  have hr0 : 0 ≤ r := by omega
  have hdiv := (Int.ediv_emod_unique (a := 2 * (D : ℤ) + Pz) (b := 2 * Pz) (q := Y) (r := r)
    (by omega)).2 ⟨by linarith, hr0, by omega⟩
  have hYs : Y = (specAccTerm D d : ℤ) := by
    rw [← accRound_eq_spec D hD d, ← hPz]; exact hdiv.1.symm
  rw [hYc, hYs]
  push_cast
  rfl

/-- Index of the first MT5 constraint of step `s` (after 22 schedule, 32 MT1, 4 x 8 lane). -/
def mt5Index (s : ℕ) : ℕ := 22 + 32 + 32 + 22 * s

/-- Inventory index of step `s`'s TENSIXSHIFT lookup (after the four lane lookups). -/
def accShiftLookupIndex (s : ℕ) : ℕ := 40 + s

/-- Inventory index of the first of step `s`'s accumulator-term range checks. -/
def accTermRangeLookupIndex (s : ℕ) : ℕ := 66 + 6 * s

/-- **MT5, soundness of the accumulator term.** If the two MT5 constraints vanish, the
TENSIXSHIFT lookup of key `X - de` and the six range checks of the accumulator term hold, and the
step's input significand is the image of a natural `D < 2^24`, then the shift key is a natural
`d ≤ 255` and the term value is the specification's `W` for `D` and `d`. -/
theorem mt5_acc_term (lv nv pi : Row Fp) (s : ℕ) (hs : s < 2)
    -- stark.rs:611-618 (`eval_term`, called at stark.rs:714): 2D + P = 2P·W + r', r' + bound + 1 = 2P
    (hId : Air.constraint (mt5Index s) lv nv pi = 0)
    (hSl : Air.constraint (mt5Index s + 1) lv nv pi = 0)
    -- ctl.rs:144-152: TENSIXSHIFT(X - de; shift_power)
    (hShift : (Air.lookup (accShiftLookupIndex s) lv nv pi).Holds)
    -- ctl.rs:153-155: the six range checks of the accumulator term
    (hRC : ∀ k < 6, (Air.lookup (accTermRangeLookupIndex s + k) lv nv pi).Holds)
    (D : ℕ) (hD : D < 2 ^ 24) (hDc : stepInSignificand lv s = (D : Fp)) :
    ∃ d : ℕ, d ≤ 255 ∧ lv (colStep s).commonExponent - stepInExponent lv s = (d : Fp)
      ∧ termValue lv (colStep s).accTerm = ((specAccTerm D d : ℕ) : Fp) := by
  have rc0 := hRC 0 (by norm_num)
  have rc1 := hRC 1 (by norm_num)
  have rc2 := hRC 2 (by norm_num)
  have rc3 := hRC 3 (by norm_num)
  have rc4 := hRC 4 (by norm_num)
  have rc5 := hRC 5 (by norm_num)
  clear hRC
  interval_cases s
  all_goals
    simp only [mt5Index, accShiftLookupIndex, accTermRangeLookupIndex, Nat.reduceMul,
      Nat.reduceAdd, Air.constraint_at_86, Air.constraint_at_87, Air.constraint_at_108,
      Air.constraint_at_109, Air.lookup_at_40, Air.lookup_at_41,
      Air.lookup_at_66, Air.lookup_at_67, Air.lookup_at_68, Air.lookup_at_69, Air.lookup_at_70,
      Air.lookup_at_71, Air.lookup_at_72, Air.lookup_at_73, Air.lookup_at_74, Air.lookup_at_75,
      Air.lookup_at_76, Air.lookup_at_77,
      Air.Lookup.Holds, InTable, forall_const, tensixShiftPower,
      Air.constraint_86, Air.constraint_87, Air.constraint_108, Air.constraint_109,
      Air.lookup_40, Air.lookup_41,
      Air.lookup_66, Air.lookup_67, Air.lookup_68, Air.lookup_69, Air.lookup_70, Air.lookup_71,
      Air.lookup_72, Air.lookup_73, Air.lookup_74, Air.lookup_75, Air.lookup_76, Air.lookup_77]
      at hId hSl hShift rc0 rc1 rc2 rc3 rc4 rc5
    obtain ⟨d, hd, hkey, hP⟩ := hShift
    simp only [stepInSignificand, stepInExponent, termValue, limbs, colStep, termColsAt,
      Nat.reduceMul, Nat.reduceAdd, one_ne_zero, ↓reduceIte] at hDc ⊢
    refine ⟨d, hd, by rw [← hkey]; ring, ?_⟩
    exact accTerm_core _ _ _ _ _ _ _ _ D d hD hDc hP rc0 rc1 rc2 rc3 rc4 rc5
      (by linear_combination hId) (by linear_combination hSl)

end TensixFormal
