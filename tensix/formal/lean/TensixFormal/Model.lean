import TensixFormal.Generated

/-!
# Names for the columns and positions the theorems talk about

The theorems take the *extracted* constraints and lookups of `Generated.lean` as hypotheses,
selected by position. This file gives the column layout as structures (so a conclusion can say
"the value of lane term `l`"), the recomposition of limbs as the Rust source writes it, and
the positions of the mechanised groups in the emission order. `Layout.lean` proves every
structured column index equal to the extracted index of the Rust field of that name. A wrong
position cannot make a proof succeed by accident: the proofs unfold the extracted polynomial at
that position and must close with it.

Rust references are to `zk-pow/src/v4/circuit/` at commit `eb33a7b7`:
`matmul_tensix/columns.rs`, `matmul_tensix/stark.rs`, `matmul_tensix/ctl.rs`, `luts/tensix.rs`,
`luts/stark.rs`.
-/

namespace TensixFormal

/-- A trace row: column index to value. Indices at or above 375 are never read. -/
abbrev Row (F : Type) := ℕ → F

/-! ## Column layout (columns.rs:100-152, `MatmulTensixColumnsView`, `repr(C)`) -/

/-- `aligned_products[i]`, columns.rs:122 (after 11 schedule columns and 2 x 32 codes). -/
def colAligned (i : ℕ) : ℕ := 75 + i
/-- `lanes[l]`, columns.rs:129; field order of `LaneView`, columns.rs:35-45. -/
def colLaneAnchor (l : ℕ) : ℕ := 171 + 6 * l
def colLaneLive (l : ℕ) : ℕ := 171 + 6 * l + 1
/-- `acc_in_*`, columns.rs:135-137. -/
def colAccInExponent : ℕ := 224
def colAccInSignificand : ℕ := 225

/-- The seven columns of a `TermView` (columns.rs:51-63), as indices. -/
structure TermCols where
  shiftPower : ℕ
  valueLo : ℕ
  valueHi : ℕ
  remainderLo : ℕ
  remainderHi : ℕ
  remainderBoundLo : ℕ
  remainderBoundHi : ℕ

def termColsAt (base : ℕ) : TermCols :=
  ⟨base, base + 1, base + 2, base + 3, base + 4, base + 5, base + 6⟩

/-- `lane_terms[l]`, columns.rs:131. -/
def colLaneTerm (l : ℕ) : TermCols := termColsAt (195 + 7 * l)

/-- The columns of a `StepView` (columns.rs:68-98), as indices. -/
structure StepCols where
  accTerm : TermCols
  commonExponent : ℕ
  sumSign : ℕ
  sumAbs : ℕ
  sumIsZero : ℕ
  sumWidth : ℕ
  truncationPower : ℕ
  liftingPower : ℕ
  normalizedLo : ℕ
  normalizedHi : ℕ
  normalizedRemainder : ℕ
  roundUp : ℕ
  roundSlack : ℕ
  roundCarry : ℕ
  carrySlackInverse : ℕ
  outSign : ℕ
  outExponent : ℕ
  outSignificand : ℕ

/-- `steps[s]`, columns.rs:138. -/
def colStep (s : ℕ) : StepCols :=
  let b := 226 + 24 * s
  { accTerm := termColsAt b
    commonExponent := b + 7
    sumSign := b + 8
    sumAbs := b + 9
    sumIsZero := b + 10
    sumWidth := b + 11
    truncationPower := b + 12
    liftingPower := b + 13
    normalizedLo := b + 14
    normalizedHi := b + 15
    normalizedRemainder := b + 16
    roundUp := b + 17
    roundSlack := b + 18
    roundCarry := b + 19
    carrySlackInverse := b + 20
    outSign := b + 21
    outExponent := b + 22
    outSignificand := b + 23 }

section Values

variable {F : Type} [CommRing F]

/-! ## Recomposed values (stark.rs) -/

/-- `limbs`, stark.rs:593-596: `mad(hi, 2^16, lo)`. -/
def limbs (lo hi : F) : F := hi * 65536 + lo

/-- `term_value`, stark.rs:599-603; `TERM_VALUE_OFFSET = 2^28`, stark.rs:111. -/
def termValue (row : Row F) (t : TermCols) : F :=
  limbs (row t.valueLo) (row t.valueHi) - 268435456

/-- `r'` of a term, stark.rs:609. -/
def termRemainder (row : Row F) (t : TermCols) : F :=
  limbs (row t.remainderLo) (row t.remainderHi)

/-- `2P - 1 - r'` of a term, stark.rs:610. -/
def termBound (row : Row F) (t : TermCols) : F :=
  limbs (row t.remainderBoundLo) (row t.remainderBoundHi)

/-- `q` of a step, stark.rs:745. -/
def stepQ (row : Row F) (c : StepCols) : F := limbs (row c.normalizedLo) (row c.normalizedHi)

/-! ## Lookup key (ctl.rs) -/

/-- TENSIXSHIFT key of lane `l`, ctl.rs:131-143: `X - anchor - 108 * live`, with `X` the common
exponent of step `l / 2`. -/
def laneShiftKey (row : Row F) (l : ℕ) : F :=
  row (colStep (l / 2)).commonExponent - row (colLaneAnchor l) - 108 * row (colLaneLive l)

end Values

/-! ## Position of the mechanised items in the extracted lists

Emission order of `eval_matmul_tensix_constraints` (stark.rs:628-859): 22 schedule constraints,
MT1 (32), then per lane MT2 (2), MT3 (4), MT4 (2), then per step MT5 (2), MT6 (1), MT7 (5),
MT8 (1), MT9 (3), MT10 (4), MT11 (6). Inventory order of `matmul_tensix_lut_lookups`
(ctl.rs:90-246): TENSIXALIGN (32), RC16 of `anchor - live` (4), TENSIXSHIFT (6), term range
checks (6 x 6), then per step WIDTH32 and seven RC16.
-/

/-- Index of the first MT4 constraint of lane `l`. -/
def mt4Index (l : ℕ) : ℕ := 22 + 32 + 8 * l + 6

/-- Index of the MT8 constraint of step `s`; MT9 and MT10 follow. -/
def mt8Index (s : ℕ) : ℕ := 22 + 32 + 32 + 22 * s + 8

/-- Inventory index of lane `l`'s TENSIXSHIFT lookup (after 32 TENSIXALIGN and 4 RC16). -/
def laneShiftLookupIndex (l : ℕ) : ℕ := 36 + l

/-- Inventory index of the first of lane term `l`'s six range checks. -/
def laneTermRangeLookupIndex (l : ℕ) : ℕ := 42 + 6 * l

/-- Inventory index of step `s`'s WIDTH32 lookup; its seven range checks follow. -/
def stepLookupIndex (s : ℕ) : ℕ := 78 + 8 * s

end TensixFormal
