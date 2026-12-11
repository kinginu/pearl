import TensixFormal.Generated

/-!
# What a lookup means

The lookup argument itself is outside this development. Its guarantee is taken in this form: on
a row where a lookup's filter evaluates to 1, the tuple `keys ++ values` is a row of the table.
The tables are given by their row functions, transcribed by hand from the Rust generators cited
on each case. This file is part of the trusted statement.
-/

namespace TensixFormal

open Air

/-! ## TENSIXALIGN row function

A transcription of the Rust row function, in the Rust's own terms (it does not use
`Spec.decode`). `AlignTable.lean` proves it agrees with the specification; that the committed
table consists of exactly these rows is checked by an exhaustive comparison outside the kernel
(`tools/check.sh`). Rust's `u64`/`i64` arithmetic does not overflow on these values, so it is
written with `ℕ`/`ℤ`. -/

/-- `is_rejected_code`, luts/tensix.rs:33-35: `code & 0x7F == 0x7F`. -/
def isRejectedCode (code : ℕ) : Bool := code &&& 0x7F == 0x7F

/-- `bit_length`, luts/tensix.rs:53-55: `64 - leading_zeros(x)` for a `u64`. -/
def bitLength (x : ℕ) : ℕ := if x = 0 then 0 else Nat.log2 x + 1

/-- `decode_e4m3`, luts/tensix.rs:39-51: `(sign, q, E)`, or `none` for a zero. The subnormal
case `p = 63 - m.leading_zeros()` is `bitLength m - 1`. -/
def decodeE4M3 (code : ℕ) : Option (Bool × ℕ × ℤ) :=
  let sign := code >>> 7 == 1
  let e : ℤ := ((code >>> 3) &&& 0xF : ℕ)
  let m := code &&& 7
  if e = 0 ∧ m = 0 then none
  else if e = 0 then
    let p : ℤ := 63 - (64 - bitLength m : ℕ)
    some (sign, m <<< (3 - p).toNat, p - 9)
  else some (sign, 8 + m, e - 7)

/-- `TensixProduct`, luts/tensix.rs:58-69. -/
structure TensixProduct where
  p : ℕ
  sign : Bool
  exponent : ℕ
  binade : ℕ

/-- `TensixProduct::new`, luts/tensix.rs:72-86; `PRODUCT_EXPONENT_BIAS = 19` (line 19),
`BINADE_BIAS = 139` (line 25). The `as u64` casts are `Int.toNat` (the values are
non-negative). -/
def TensixProduct.new (codeA codeB : ℕ) : TensixProduct :=
  match decodeE4M3 codeA, decodeE4M3 codeB with
  | some (sa, qa, ea), some (sb, qb, eb) =>
    let qq := qa * qb
    let t := ea + eb
    { p := 16 * qq
      sign := sa != sb
      exponent := (t + 19).toNat
      binade := (t + (bitLength qq : ℤ) - 7 + 139).toNat }
  | _, _ => { p := 0, sign := false, exponent := 0, binade := 0 }

/-- `TensixProduct::aligned`, luts/tensix.rs:88-97; `VANISH_SHIFT = 13` (line 21). -/
def TensixProduct.aligned (pr : TensixProduct) (shift : ℕ) : ℤ :=
  let mag : ℤ :=
    if shift = 0 then pr.p
    else if shift ≥ 13 then 0
    else ((pr.p + (1 <<< (shift - 1))) >>> shift : ℕ)
  if pr.sign then -mag else mag

/-- `tensix_align_row`, luts/tensix.rs:100-113: key `(code_a, code_b, shift)`, values
`(A, PRODUCT_EXPONENT, code_a, code_b, BINADE)`; `TENSIX_REJECT_EXPONENT = 2^32` (line 29). -/
def tensixAlignRow (a b s : ℕ) : ℤ × ℕ × ℕ × ℕ × ℕ :=
  if isRejectedCode a || isRejectedCode b then (0, 2 ^ 32, a, b, 0)
  else
    let product := TensixProduct.new a b
    (product.aligned s, product.exponent, a, b, product.binade)

/-- `tensix_shift_power`, luts/tensix.rs:116-118; `SHIFT_CAP = 29`, luts/tensix.rs:23. -/
def tensixShiftPower (d : ℕ) : ℕ := 2 ^ min d 29

/-- WIDTH32 values for width `w`, luts/stark.rs:154-158: `(2^max(w-24,0), 2^max(24-w,0))`.
Subtraction on `ℕ` is truncated, as `saturating_sub` is. -/
def width32Trunc (w : ℕ) : ℕ := 2 ^ (w - 24)
def width32Lift (w : ℕ) : ℕ := 2 ^ (24 - w)

variable {F : Type} [CommRing F]

/-- Membership of a key/value tuple in a table.

* `Range16`: the ramp `[0, 2^16)`.
* `Bytes2`: two bytes.
* `TensixShift`: key `d` in `[0, 255]`, value `2^min(d, 29)` (luts/tensix.rs:115-118).
* `Width32`: key `w` in `[1, 32]`, no key 0 (luts/stark.rs:356-359), values as above.
* `TensixAlign`: key `code_a + 256·code_b + 65536·shift` for bytes `code_a`, `code_b` and
  `shift` in `[0, 35]`, values `tensixAlignRow code_a code_b shift`. That the committed table
  holds these rows is checked outside the kernel (see `tensixAlignRow`). -/
def InTable : Table → List F → List F → Prop
  | .Range16, [k], [] => ∃ n : ℕ, n < 65536 ∧ k = (n : F)
  | .Bytes2, [a, b], [] => (∃ n : ℕ, n < 256 ∧ a = (n : F)) ∧ ∃ n : ℕ, n < 256 ∧ b = (n : F)
  | .TensixShift, [k], [v] => ∃ d : ℕ, d ≤ 255 ∧ k = (d : F) ∧ v = ((tensixShiftPower d : ℕ) : F)
  | .Width32, [k], [t, u] =>
      ∃ w : ℕ, 1 ≤ w ∧ w ≤ 32 ∧ k = (w : F) ∧ t = ((width32Trunc w : ℕ) : F)
        ∧ u = ((width32Lift w : ℕ) : F)
  | .TensixAlign, [k], [vA, vE, va, vb, vbin] =>
      ∃ a b s : ℕ, a < 256 ∧ b < 256 ∧ s < 36 ∧ k = ((a + 256 * b + 65536 * s : ℕ) : F)
        ∧ vA = (((tensixAlignRow a b s).1 : ℤ) : F)
        ∧ vE = (((tensixAlignRow a b s).2.1 : ℕ) : F)
        ∧ va = (((tensixAlignRow a b s).2.2.1 : ℕ) : F)
        ∧ vb = (((tensixAlignRow a b s).2.2.2.1 : ℕ) : F)
        ∧ vbin = (((tensixAlignRow a b s).2.2.2.2 : ℕ) : F)
  | _, _, _ => False

/-- The guarantee taken from the lookup argument for one instance on one row. -/
def Air.Lookup.Holds (lk : Lookup F) : Prop :=
  lk.filter = 1 → InTable lk.table lk.keys lk.values

/-! ## The row functions above describe the committed tables

`Generated.lean` carries the rows of TENSIXSHIFT and WIDTH32 as the Rust table generator
(`lut_precommitted_values`, the data behind the setup commitment) produces them, padding
included, and the fact that RANGE16 is the ramp. Every committed row is a row in the sense of
`InTable`. How the lookup argument reads a committed row is still outside this development.
-/

theorem tableRange16_rows : Air.tableRange16RampRows = 65536 := rfl

theorem tableTensixShift_rows :
    ∀ r ∈ Air.tableTensixShift, ∃ d : ℕ, d ≤ 255 ∧ r = [d, tensixShiftPower d] := by
  have h : (Air.tableTensixShift.all fun r =>
      decide (r.headD 0 ≤ 255 ∧ r = [r.headD 0, tensixShiftPower (r.headD 0)])) = true := by
    decide +kernel
  intro r hr
  have := List.all_eq_true.1 h r hr
  simp only [decide_eq_true_eq] at this
  exact ⟨r.headD 0, this.1, this.2⟩

theorem tableWidth32_rows :
    ∀ r ∈ Air.tableWidth32, ∃ w : ℕ, 1 ≤ w ∧ w ≤ 32 ∧ r = [w, width32Trunc w, width32Lift w] := by
  have h : (Air.tableWidth32.all fun r =>
      decide (1 ≤ r.headD 0 ∧ r.headD 0 ≤ 32
        ∧ r = [r.headD 0, width32Trunc (r.headD 0), width32Lift (r.headD 0)])) = true := by
    decide +kernel
  intro r hr
  have := List.all_eq_true.1 h r hr
  simp only [decide_eq_true_eq] at this
  exact ⟨r.headD 0, this.1, this.2.1, this.2.2⟩

end TensixFormal
