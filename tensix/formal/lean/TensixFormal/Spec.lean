import Mathlib

/-!
# The specification

Transcribed from `pip-9999.md`: the pseudocode of section `MatMul_TENSIX` (`DECODE`, `STEP`,
`CELL`) and section `Jackpot policy census`. This file is part of the trusted statement: a reader
compares it with the specification text.

The first part (namespace `TensixFormal`) holds the pieces of `STEP` the gadget theorems name;
the full specification (namespace `TensixFormal.Spec`) is built on them.

`/` on `ℤ` with a positive divisor is the floor (`specLaneTerm_floor` states this without
reference to the library's division); `/` on `ℕ` is the floor.
-/

namespace TensixFormal

/-- `U_L = S_L·2^13 if n_L = 0, else floor((S_L·2^13 + 2^(n_L−1)) / 2^n_L)`, `n_L = min(X − X_L, 31)`
(signed floor). The argument `d` is `X − X_L`. -/
def specLaneTerm (S : ℤ) (d : ℕ) : ℤ :=
  if min d 31 = 0 then S * 2 ^ 13
  else (S * 2 ^ 13 + 2 ^ (min d 31 - 1)) / 2 ^ (min d 31)

/-- The division in `specLaneTerm` is the signed floor. -/
theorem specLaneTerm_floor (S : ℤ) (d : ℕ) (h : min d 31 ≠ 0) :
    2 ^ (min d 31) * specLaneTerm S d ≤ S * 2 ^ 13 + 2 ^ (min d 31 - 1) ∧
      S * 2 ^ 13 + 2 ^ (min d 31 - 1) < 2 ^ (min d 31) * (specLaneTerm S d + 1) := by
  have hpos : (0 : ℤ) < 2 ^ (min d 31) := by positivity
  simp only [specLaneTerm, h, ↓reduceIte]
  constructor
  · exact Int.mul_ediv_self_le (ne_of_gt hpos)
  · have := Int.lt_ediv_add_one_mul_self (S * 2 ^ 13 + 2 ^ (min d 31 - 1)) hpos
    linarith

/-- `t = floor(log2 mg)` for the magnitude `mg = |V| > 0`. -/
def specT (mg : ℕ) : ℕ := Nat.log 2 mg

/-- The significand before the carry test:
`f = mg·2^(23−t)` if `t ≤ 23`, else `floor((mg + 2^(t−24)) / 2^(t−23))`. -/
def specF0 (mg : ℕ) : ℕ :=
  if specT mg ≤ 23 then mg * 2 ^ (23 - specT mg)
  else (mg + 2 ^ (specT mg - 24)) / 2 ^ (specT mg - 23)

/-- The final significand: `if f = 2^24: f = 2^23`. -/
def specF (mg : ℕ) : ℕ := if specF0 mg = 2 ^ 24 then 2 ^ 23 else specF0 mg

/-- `R − X = t − 23`, plus one when the rounding carries. -/
def specExponentOffset (mg : ℕ) : ℤ :=
  (specT mg : ℤ) - 23 + (if specF0 mg = 2 ^ 24 then 1 else 0)

end TensixFormal

/-!
# `DECODE`, `STEP`, `CELL` and the census

Bytes and FP32 words are natural numbers, operand vectors are functions from the index to the
byte. A rejected operand makes `step` and `cell` return `none`. Nothing here refers to the AIR.
-/

namespace TensixFormal.Spec

/-- The result of `DECODE`: `REJECT`, `ZERO`, or `value = (−1)^s · q · 2^(E−3)` with
`neg = (s = 1)`. -/
inductive Decoded
  | reject
  | zero
  | val (neg : Bool) (q : ℕ) (E : ℤ)
  deriving DecidableEq, Repr

/-- `DECODE(x), x a byte:`
```
if x ∈ {0x7F, 0xFF}: REJECT
s = x>>7, e = (x>>3)&15, m = x&7
if e = 0 and m = 0: ZERO
if e ≥ 1:  q = 8 + m,          E = e − 7
if e = 0:  p = floor(log2 m),  q = m·2^(3−p),  E = p − 9
```
-/
def decode (x : ℕ) : Decoded :=
  if x = 0x7F ∨ x = 0xFF then .reject
  else
    let s := x >>> 7
    let e := (x >>> 3) &&& 15
    let m := x &&& 7
    if e = 0 ∧ m = 0 then .zero
    else if 1 ≤ e then .val (s == 1) (8 + m) ((e : ℤ) - 7)
    else
      let p := Nat.log 2 m
      .val (s == 1) (m * 2 ^ (3 - p)) ((p : ℤ) - 9)

/-! ## Lanes -/

/-- A live product `j`: its sign `sa_j ⊕ sb_j`, `P_j = 16·qa_j·qb_j` and `T_j = Ea_j + Eb_j`. -/
structure Product where
  neg : Bool
  P : ℕ
  T : ℤ
  deriving DecidableEq, Repr

/-- `Product j is live iff a_j and b_j are both non-zero.` `none` if it is not live (a rejected
operand is not live either; `lane` rejects it separately).
`T_j = Ea_j + Eb_j`, `P_j = 16·qa_j·qb_j`. -/
def liveProduct (x y : ℕ) : Option Product :=
  match decode x, decode y with
  | .val sa qa Ea, .val sb qb Eb => some ⟨xor sa sb, 16 * qa * qb, Ea + Eb⟩
  | _, _ => none

/-- Some operand among the 8 pairs `j = 0..7` decodes to `REJECT`. -/
def laneRejects (a b : ℕ → ℕ) : Bool :=
  (List.range 8).any fun j => decode (a j) == .reject || decode (b j) == .reject

/-- The live products among `j = 0..7`, in order. -/
def laneProducts (a b : ℕ → ℕ) : List Product :=
  (List.range 8).filterMap fun j => liveProduct (a j) (b j)

/-- `M_L = max over live j of T_j`; `none` if no product is live. -/
def laneMax (a b : ℕ → ℕ) : Option ℤ :=
  ((laneProducts a b).map (·.T)).max?

/-- `A_j = P_j if s_j = 0, else floor((P_j + 2^(s_j−1)) / 2^s_j)`. -/
def alignA (P s : ℕ) : ℕ :=
  if s = 0 then P else (P + 2 ^ (s - 1)) / 2 ^ s

/-- `(−1)^(sa_j ⊕ sb_j) · A_j`, with `neg = sa_j ⊕ sb_j`. -/
def signed (neg : Bool) (A : ℕ) : ℤ :=
  if neg then -(A : ℤ) else A

/-- The lane state `STEP` uses: `X_L` and `S_L`. -/
structure Lane where
  X : ℕ
  S : ℤ
  deriving DecidableEq, Repr

/-- One lane, products `j = 0..7` of the given vectors (`step` passes the offset vectors):
```
If no product is live:  X_L = 0, S_L = 0.
Else:
  M_L = max over live j of T_j;   X_L = M_L + 127
  s_j = M_L − T_j  (≥ 0)
  A_j = P_j if s_j = 0, else floor((P_j + 2^(s_j−1)) / 2^s_j)
  S_L = Σ_live (−1)^(sa_j ⊕ sb_j) · A_j
```
`none` iff some operand of the 8 pairs is rejected. `X_L` is a natural number: `M_L ≥ −18`. -/
def lane (a b : ℕ → ℕ) : Option Lane :=
  if laneRejects a b then none
  else
    match laneMax a b with
    | none => some ⟨0, 0⟩
    | some M =>
      some ⟨(M + 127).toNat,
        ((laneProducts a b).map fun p => signed p.neg (alignA p.P (M - p.T).toNat)).sum⟩

/-! ## `STEP` and `CELL` -/

/-- Everything in `STEP` after the lanes. `acc` is a 32-bit word.
```
Dst: de = (acc>>23)&0xFF.
  If de = 0: D = 0.   Else: D = 2^23 + (acc & 0x7FFFFF), ds = acc>>31
X = max(X_0, X_1, de);  if X = 0: return 0x00000000
U_L = S_L·2^13 if n_L = 0, else floor((S_L·2^13 + 2^(n_L−1)) / 2^n_L),  n_L = min(X − X_L, 31)
W   = D if n_d = 0, else floor((D + 2^(n_d−1)) / 2^n_d),  n_d = min(X − de, 31)
W' = −W if ds = 1 and de ≠ 0, else W
V = U_0 + U_1 + W'
If V = 0: return 0x00000000
sgn = [V < 0], mg = |V|, t = floor(log2 mg), R = X + t − 23
If t ≤ 23: f = mg·2^(23−t)
Else:      f = floor((mg + 2^(t−24)) / 2^(t−23));  if f = 2^24: f = 2^23, R = R + 1
If R ≤ 0: return 0x00000000;  if R ≥ 255: return sgn<<31 | 0x7F800000
return sgn<<31 | R<<23 | (f − 2^23)
```
`U_L` is `specLaneTerm S_L (X − X_L)`; `t`, `f` and `R − X` are `specT`, `specF` and
`specExponentOffset` of `mg` (for `t ≤ 23` the carry test cannot fire, `specF0 < 2^24`). -/
def stepCore (acc : ℕ) (l0 l1 : Lane) : ℕ :=
  let de := (acc >>> 23) &&& 0xFF
  let D : ℕ := if de = 0 then 0 else 2 ^ 23 + (acc &&& 0x7FFFFF)
  let ds := acc >>> 31
  let X := max (max l0.X l1.X) de
  if X = 0 then 0x00000000
  else
    let U0 := specLaneTerm l0.S (X - l0.X)
    let U1 := specLaneTerm l1.S (X - l1.X)
    let nd := min (X - de) 31
    let W : ℕ := if nd = 0 then D else (D + 2 ^ (nd - 1)) / 2 ^ nd
    let W' : ℤ := if ds = 1 ∧ de ≠ 0 then -(W : ℤ) else W
    let V := U0 + U1 + W'
    if V = 0 then 0x00000000
    else
      let sgn : ℕ := if V < 0 then 1 else 0
      let mg := V.natAbs
      let R : ℤ := (X : ℤ) + specExponentOffset mg
      let f := specF mg
      if R ≤ 0 then 0x00000000
      else if 255 ≤ R then sgn <<< 31 ||| 0x7F800000
      else sgn <<< 31 ||| R.toNat <<< 23 ||| (f - 2 ^ 23)

/-- `STEP(acc, a[0..16), b[0..16))`: lane 0 is products `0..7`, lane 1 products `8..15`.
`none` if an operand is rejected. -/
def step (acc : ℕ) (a b : ℕ → ℕ) : Option ℕ := do
  let l0 ← lane a b
  let l1 ← lane (fun j => a (8 + j)) (fun j => b (8 + j))
  pure (stepCore acc l0 l1)

/-- The accumulator of `CELL` after `n` steps: `acc = 0x00000000; for g = 0 … n−1:
acc = STEP(acc, a[16g..16g+16), b[16g..16g+16))`. -/
def cellPrefix (a b : ℕ → ℕ) : ℕ → Option ℕ
  | 0 => some 0x00000000
  | n + 1 => do
    let acc ← cellPrefix a b n
    step acc (fun j => a (16 * n + j)) (fun j => b (16 * n + j))

/-- `CELL(a[0..k), b[0..k)), 32 | k: acc = 0x00000000; for g = 0 … k/16−1:
acc = STEP(acc, a[16g..16g+16), b[16g..16g+16)); output acc.`
The side condition `32 | k` is the caller's; this definition reads `k/16` for any `k`. -/
def cell (k : ℕ) (a b : ℕ → ℕ) : Option ℕ :=
  cellPrefix a b (k / 16)

/-! ## Jackpot policy census -/

/-- The exact magnitude `|x · y|` of a product of two bytes, `qa·2^(Ea−3) · qb·2^(Eb−3)`;
0 if either is zero (or rejected). -/
def productMag (x y : ℕ) : ℚ :=
  match decode x, decode y with
  | .val _ qa Ea, .val _ qb Eb => ((qa : ℚ) * 2 ^ (Ea - 3)) * ((qb : ℚ) * 2 ^ (Eb - 3))
  | _, _ => 0

/-- `|U[i,u] · V[j,u]|`, the exact product magnitude at position `u`. -/
def prodMag (a b : ℕ → ℕ) (u : ℕ) : ℚ :=
  productMag (a u) (b u)

/-- The magnitude of an FP32 accumulator word, read as `STEP` reads `Dst`: 0 if the exponent
field `de` is 0, else `(2^23 + (w & 0x7FFFFF)) · 2^(de − 127 − 23)`. -/
def fp32Mag (w : ℕ) : ℚ :=
  let de := (w >>> 23) &&& 0xFF
  if de = 0 then 0 else (((2 ^ 23 + (w &&& 0x7FFFFF) : ℕ) : ℚ)) * 2 ^ ((de : ℤ) - 127 - 23)

/-- The magnitude of the accumulator after `n` steps (0 if an operand is rejected). -/
def accMag (a b : ℕ → ℕ) (n : ℕ) : ℚ :=
  match cellPrefix a b n with
  | some w => fp32Mag w
  | none => 0

/-- `M_ij`: the largest magnitude over every exact product of the cell (`u < k`) and over the
FP32 accumulator after every one of the `k/16` steps. 0 if all of them are 0. -/
def cellMaxMag (k : ℕ) (a b : ℕ → ℕ) : ℚ :=
  (((List.range k).map (prodMag a b))
      ++ ((List.range (k / 16)).map fun n => accMag a b (n + 1))).foldr max 0

/-- `M_L` of lane `m` (positions `8m … 8m+7`); `none` if it has no live product. -/
def laneAnchor (a b : ℕ → ℕ) (m : ℕ) : Option ℤ :=
  laneMax (fun j => a (8 * m + j)) (fun j => b (8 * m + j))

/-- `q = max( M_L − 10, e(M_ij) − 18 )` for summand `u`, `L` the lane `m = floor(u/8)`,
`e(x) = floor(log2 x)`. A branch whose set is empty (no live product in the lane, `M_ij = 0`)
is omitted; `none` if both are. -/
def gridQ (k : ℕ) (a b : ℕ → ℕ) (u : ℕ) : Option ℤ :=
  let first : Option ℤ := (laneAnchor a b (u / 8)).map (· - 10)
  let Mij := cellMaxMag k a b
  let second : Option ℤ := if Mij = 0 then none else some (Int.log 2 Mij - 18)
  match first, second with
  | some x, some y => some (max x y)
  | some x, none => some x
  | none, some y => some y
  | none, none => none

/-- Skip rule `lambda_A + lambda_B < 128·E_GRID + 45952`, `E_GRID = q + 157`; not skippable if
`q` does not exist. -/
def skippable (k : ℕ) (a b lamA lamB : ℕ → ℕ) (u : ℕ) : Prop :=
  match gridQ k a b u with
  | none => False
  | some q => ((lamA u + lamB u : ℕ) : ℤ) < 128 * (q + 157) + 45952

instance (k : ℕ) (a b lamA lamB : ℕ → ℕ) (u : ℕ) : Decidable (skippable k a b lamA lamB u) := by
  unfold skippable
  split <;> infer_instance

/-- The census count of a cell: the number of summands `u < k` that are skippable. -/
def censusSkips (k : ℕ) (a b lamA lamB : ℕ → ℕ) : ℕ :=
  ((List.range k).filter fun u => decide (skippable k a b lamA lamB u)).length

end TensixFormal.Spec
