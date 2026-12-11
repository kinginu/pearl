import TensixFormal.Trace
import TensixFormal.Spec

/-!
# How a row's columns represent the specification's values

Shared vocabulary of the gadget theorems and the composition. Nothing here is a hypothesis of
the final theorem; these predicates are established from the constraints.
-/

namespace TensixFormal

/-- The operand codes a row holds, as natural numbers (`operand_codes_a[i]`, `operand_codes_b[i]`). -/
def codeA (lv : Row Fp) (i : ℕ) : ℕ := (lv (11 + i)).val
def codeB (lv : Row Fp) (i : ℕ) : ℕ := (lv (43 + i)).val

/-- An FP32 triple `(sign, exponent field, 24-bit significand)` of columns represents the word
`acc` and satisfies the accumulator invariant: `+0` as `(0, 0, 0)`, or a normal value with
exponent field in `[86, 254]`. -/
def AccRep (sgn e f : Fp) (acc : ℕ) : Prop :=
  (sgn = 0 ∧ e = 0 ∧ f = 0 ∧ acc = 0) ∨
    ∃ s R m : ℕ, s ≤ 1 ∧ 86 ≤ R ∧ R ≤ 254 ∧ 2 ^ 23 ≤ m ∧ m < 2 ^ 24
      ∧ sgn = (s : Fp) ∧ e = (R : Fp) ∧ f = (m : Fp)
      ∧ acc = s * 2 ^ 31 + R * 2 ^ 23 + (m - 2 ^ 23)

/-- The accumulator triple step `s` of a row reads: `acc_in_*` for step 0, step 0's output for
step 1 (stark.rs:702-707). -/
def stepInSign (lv : Row Fp) (s : ℕ) : Fp := if s = 0 then lv 223 else lv (colStep 0).outSign
def stepInExponent (lv : Row Fp) (s : ℕ) : Fp := if s = 0 then lv 224 else lv (colStep 0).outExponent
def stepInSignificand (lv : Row Fp) (s : ℕ) : Fp :=
  if s = 0 then lv 225 else lv (colStep 0).outSignificand

/-- Lane `l` of a row holds the specification's lane state `L`: the lane exponent
`anchor + 108·live` is `X_L`, and the aligned products are integers of magnitude at most 3600
that sum to `S_L`. -/
def LaneRep (lv : Row Fp) (l : ℕ) (L : Spec.Lane) : Prop :=
  lv (colLaneAnchor l) + 108 * lv (colLaneLive l) = (L.X : Fp)
    ∧ (L.X = 0 ∨ (109 ≤ L.X ∧ L.X ≤ 143))
    ∧ (L.X = 0 → L.S = 0)
    ∧ ∃ A : ℕ → ℤ, (∀ j < 8, |A j| ≤ 3600 ∧ lv (colAligned (8 * l + j)) = (A j : Fp))
        ∧ ∑ j ∈ Finset.range 8, A j = L.S

/-- The biased binade of the exact product of two codes, as TENSIXALIGN's last column holds it:
`floor(log2 |x·y|) + 139`, and 0 for a zero product. -/
noncomputable def binadeOf (x y : ℕ) : ℕ :=
  if Spec.productMag x y = 0 then 0 else (Int.log 2 (Spec.productMag x y) + 139).toNat

/-- What the census reads from lane `l`: the liveness flag, the anchor `M_L + 19` (0 if not
live), the specification's `M_L`, and the product binades. -/
def LaneCensusRep (lv : Row Fp) (l : ℕ) (L : Spec.Lane) : Prop :=
  lv (colLaneLive l) = (if L.X = 0 then 0 else 1)
    ∧ lv (colLaneAnchor l) = ((L.X - 108 : ℕ) : Fp)
    ∧ Spec.laneMax (fun j => codeA lv (8 * l + j)) (fun j => codeB lv (8 * l + j))
        = (if L.X = 0 then none else some ((L.X : ℤ) - 127))
    ∧ ∀ j < 8, lv (139 + (8 * l + j)) = (binadeOf (codeA lv (8 * l + j)) (codeB lv (8 * l + j)) : Fp)
        ∧ binadeOf (codeA lv (8 * l + j)) (codeB lv (8 * l + j)) ≤ 156
        ∧ (binadeOf (codeA lv (8 * l + j)) (codeB lv (8 * l + j)) = 0
            ↔ Spec.productMag (codeA lv (8 * l + j)) (codeB lv (8 * l + j)) = 0)

end TensixFormal
