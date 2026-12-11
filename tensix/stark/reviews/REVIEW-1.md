# REVIEW-1: adversarial soundness review of the Tensix matmul AIR skeleton

Reviewed: `zk-pow/src/v4/circuit/matmul_tensix/{columns,stark,ctl,tests}.rs` at `a4544d5a` (branch
`tensix-device`), against `pip-9999.md` (`MatMul_TENSIX`, census, constants) and `stark/DESIGN.md`.
Field: Goldilocks, `p = 2^64 - 2^32 + 1` (tests use `GoldilocksField`; the AIR is generic over
`RichField`). Date: 2026-12-08.

## Verdict

No accepted wrong witness was found. For every constraint group MT1–MT16 I could derive, from
the constraints and the lookup domains alone, that the exported values (cell FP32 word,
`cell_skips`) are either the specification's values or, for `cell_skips`, an over-count. About
8.7 million dishonest witnesses were checked against the real constraint evaluator and native
table mirrors; none was accepted with a wrong result or an under-counted census.

This verdict covers the row arithmetic as written. It does not cover the parts that do not exist
(the two new tables as committed AIRs, the CTL wiring, prove/verify), and it relies on upstream
for the schedule, InputQuant and the starky lookup argument (see "Not checked").

There are two findings that need a decision before the tables are committed (F1, F2), and several
low-severity ones.

## Findings, by severity

### F1 (medium; table content, decide before the table becomes a consensus constant) — TENSIXALIGN serves the codes the PIP rejects

- Group: MT1 / TENSIXALIGN (`stark.rs:120-134`, `184-193`; DESIGN §12.4).
- Gap: the PIP says `DECODE(0x7F|0xFF) = REJECT` and "a verifier MUST reject a tile whose operands
  contain `0x7F` or `0xFF`". The table as specified has rows for them with a literal decode
  (`q = 15, E = 8`, value ±480). The matmul AIR alone therefore proves a result for operands the
  specification gives no meaning.
- Witness (harness test `r9`): cell `k = 32`, `a[0] = 0x7F, b[0] = 0x38, a[9] = 0xFF, b[9] = 0x7F`,
  all other bytes 0. `tensix_align_row(0x7F, 0x38, 0) = (1920, 27, 127, 56, 147)`,
  `tensix_align_row(0xFF, 0x7F, 0) = (-3600, 35, 255, 127, 156)`. All 243 constraints, all 154
  lookups and the operand tuples hold; exported word `0xC8608800`.
- Why it is not exploitable today: the codes arrive from InputQuant. QCAST saturates at
  `0x7E`/`0xFE` (`api/dtype.rs:80-81`, `luts/stark.rs:91-92`), and DOWNSCALEREWRITE either passes
  the code through or emits `(code & 128) | 8e | (code & 7) | 1` with `e <= 5`
  (`luts/stark.rs:258-268`). I confirmed this by reading the table generators, not by reviewing
  the InputQuant AIR that binds the rewrite's input to QCAST's output. B200ALIGN has the same
  property.
- Fix: make the rows with `a` or `b` in `{0x7F, 0xFF}` unservable, so that the matmul AIR is
  sound on its own. Either give them an unmatchable `PRODUCT_EXPONENT` value (for example 255,
  which no `anchor - E` slot in `[0, 35]` can reach together with MT3), or leave them out of the
  key column using the "repeated valid entry" padding that upstream uses for sub-height tables.
  Cost: none in columns or constraints.
- Regression test: exhaustive table test asserting that no served row has `a & 0x7F == 0x7F` or
  `b & 0x7F == 0x7F`; a trace test like `r9` asserting a lookup failure.

### F2 (medium; unimplemented, soundness-critical) — the two new tables and all channels exist only as native mirrors

- Group: MT1, MT4, MT5 and every lookup-borne fact.
- Gap: every "≥" in the AIR (anchor ≥ E_j, X ≥ X_L, X ≥ de), every rounding of a product, and every
  range is a lookup. `tests.rs:542-581` checks them with native functions. Nothing shows that a
  committed table serves exactly these rows.
- Specific risks to check when the tables are written:
  1. TENSIXALIGN folding. DESIGN §6 says "folded like B200ALIGN". B200ALIGN stores eight
     truncations and derives slots by slot expressions (`luts/columns.rs:94`, 11 value columns for
     72 slots). Truncations are affine in stored limbs; round-half-away is not:
     `A_s = floor(P / 2^s) + bit_{s-1}(P)`. Shifts 1..12 need twelve independent rounded values per
     `(a, b)` (or a floor column plus a round-bit column per slot). A layout copied from B200ALIGN
     would serve truncated values or would not fit.
  2. Slots 13..35 must serve `A = 0` with the same `E` and `binade` as slot 0 (a vanished product
     still bounds `E_CELL`). Slots ≥ 36 and negative shifts must not exist.
  3. `a` and `b` must stay in the value tuple. The key alone (`a + 2^8 b + 2^16 s`) does not pin
     them if a consumer aliases the key; with them in the tuple, `s = anchor - E` follows as a field
     identity.
  4. Signed `A` is a field negative (`p - |A|`); the table and the consumer must use the same
     convention (the mirror does, `tests.rs:558-562`).
  5. TENSIXSHIFT has 256 live rows; the next supported height is 2^10. Padding must repeat a
     valid entry, as upstream does.
- Proposed tests: the harness test `r1` (all 2,322,576 valid `(a, b, s)` rows against an
  independent transcription of the PIP, all 256 TENSIXSHIFT rows) run against the committed
  columns through the slot expressions; `LutChecker` multiplicities and `check_ctls` on a TENSIX
  fixture.

### F3 (low; test suite) — the skeleton's tamper tests do not support the soundness claim

- `tampered_cells_break_constraints` and `tampered_lookup_columns_are_caught` change one column by
  ±1 in one row of one fixture (26 cases) and repair nothing. A prover never does that. No test
  takes a tie the other way, picks the other width, or lowers the census with dependent columns
  repaired. The fixtures also contain no carry (`q + round_up = 2^24`) and no step that cancels to
  zero from non-zero inputs (in my honest traces of the same three byte families: 0 carries, 0
  cancelled steps).
- Fix: port the harness (`/tmp/tensix-review/review.rs`, tests `r1`–`r9`) or equivalent. It is
  written against the module's own API and needs only `#[cfg(test)] mod review;`.

### F4 (low; documentation) — statements to correct or sharpen

1. DESIGN §12.5 and `stark.rs:308`: "R ≥ 1 follows from X ≥ 109 with a live lane or X = de". The
   exact invariant is stronger and is what makes MT11's one-sided guard sound: every accumulator in
   the trace is `(0,0,0)` or `(sign bit, R in [86, 254], D in [2^23, 2^24))`. Proof in "Verified as
   sound", MT11. `RC16(out_exp - 1)` is not needed.
2. DESIGN §2: `sum_abs < 2^30` and `normalized_remainder < trunc ≤ 2^6`. Honest values satisfy
   `|V| ≤ 2·28800·2^13 + 2^24 - 1 = 488,636,415 < 2^29`, so width ≤ 29 and `trunc ≤ 2^5`.
3. DESIGN §12.3: `2P·Y < 2^58` holds for canonical limbs. The scaled range checks admit aliased
   high limbs, for which the recomposed `Y + 2^28 < 2^29 + 2^16`, so the bound to quote is
   `2^58 + 2^46`. Still far below `p`.
4. `stark.rs:16`: `floor((2*S_L*2^13 + P_L) / 2*P_L)` should read `/ (2*P_L)`.
5. DESIGN §3, MT5 comment in `stark.rs:742` says "round_half_up"; it is half-up on the magnitude,
   i.e. half away from zero after the sign is applied. Correct in §4, ambiguous here.

### F5 (informational) — free columns

Columns a prover may set freely without any check failing, found by the single-column sweep and
the repair search. None reaches an exported value.

| Column | Where free | Why harmless |
| --- | --- | --- |
| `cell_result_f32_lo/hi` | non-final rows (any 16-bit value) | exported only under `is_cell_final` |
| `sum_width`, `truncation_power`, `lifting_power`, `normalized_remainder`, `round_slack` | steps with `V = 0` | MT11 forces the output to `(0,0,0)` |
| `normalized_lo/hi`, `carry_slack_inverse` (jointly) | steps with `V = 0` | same |
| `carry_slack_inverse` | steps with `round_carry = 1` | gated by `1 - c` |
| `value_lo/hi`, `remainder_lo/hi`, `remainder_bound_lo/hi` | aliased splits of the same integer | only the recomposition enters MT4/MT5/MT7 |
| `cell_nonzero` | 0 → 1 in a cell with no non-zero product | only adds certificates |
| `e_cell`, `lanes[l].grid` | upward | adds skips |
| `skip_flag` | 0 → 1 | adds skips |
| operand codes (zero products only), λ | padding rows | not on the operand channel, not exported |
| `cell_step_inv`, `col_carry_inv`, `padding_onset_inv` | where their gate is off | upstream schedule |

### F6 (informational) — reachability bounds the AIR depends on for completeness

The AIR cannot prove a step with `R ≥ 255` (MT11 guard) or a cell with `E_CELL - binade_j > 255`
for a zero product (BYTES2). Both need `|acc| ≥ 2^117`. With `k ≤ 65536` and products below
`2^17.62`, `|acc| < 2^34`, so `R ≤ 160` and `E_CELL ≤ 172`. Honest non-skip certificates are at
most `2·54207 - 128·121 - 45952 = 46974 < 2^16` (`grid ≥ E_CELL ≥ 121` in a non-zero cell).

## Verified as sound (argument per group)

Notation as DESIGN §3. "Integer" means a field element with a canonical representative that the
stated lookups force into a small range, so field identities are integer identities.

**MT1 products.** The lookup tuple is `(key, A, E, a, b, binade)`. Matching a table row
`(a*, b*, s*)` gives `a = a*`, `b = b*` from the value slots, so both codes are bytes, and then
`2^16 (anchor - E) = 2^16 s*`, i.e. `anchor - E_j = s* in [0, 35]`. `E_j` and `binade_j` are
functions of `(a, b)`; `A_j` is the row's rounding at shift `anchor - E_j`. The table function
equals the PIP's `A_j`, `T + 19` and the exact product binade on all 2,322,576 valid rows (`r1`).
Key uniqueness: the row is a function of the key. `is_padding · E_j = 0` forces zero products on
padding rows (their results are not exported in any case).

**MT2/MT3 anchor and live.** `anchor = E_j + s_j` with `s_j ≥ 0` for all eight products gives
`anchor ≥ max E`. The chain gives `prod (anchor - E_j) = 0`; the field has no zero divisors, so
`anchor = E_j` for some `j`. Hence `anchor = max E ∈ [0, 35]`. Attaining through a zero product
forces `anchor = 0`, which has no slot for any live product. `live` is a bit;
`(1 - live)·anchor = 0` and `RC16(anchor - live)` give `live = [anchor ≠ 0]`. Enumeration of
`anchor ∈ [-2, 75] × live ∈ {0,1}` with all dependants repaired accepted exactly the honest pair in
5,520 of 5,520 lanes (`r5`).

**MT4/MT5 terms.** `P` is the TENSIXSHIFT value at key `X - X_L` (or `X - de`), so the key is in
`[0, 255]` and `P = 2^min(n, 29)`. With `r', b` recomposed from RC16 limbs, `r' + b + 1 = 2P` gives
`0 ≤ r' ≤ 2P - 1`. `|2x + P - r'| < 2^31` and `|2P·Y| < 2^59`, so `2x + P = 2P·Y + r'` holds over
the integers and `Y = floor((2x + P)/(2P))`. For lanes `x = 2^13 S_L` is signed: ties go toward
+∞. For the accumulator `x = D ≥ 0` and the sign is applied in MT7: ties go away from zero. The
cap at 29 agrees with the PIP's `min(n, 31)` because `|x| < 2^28` makes every shift ≥ 29 round to
0. The scaled limb checks (`8·value_hi`, `4·remainder_hi`) do not bound the limb, but any alias
re-splits the same integer (`2^16·hi = 2^13·(8 hi)`), so `Y` is unchanged; 23,871 such aliases
were accepted with identical outputs, every uncompensated one was rejected (`r4`). Over the field,
probing 21 million remainders (all of them for `P ≤ 2^12`) admitted only the Euclidean floor (`r6`).

**MT6 common exponent.** `X - X_a`, `X - X_b`, `X - de` are TENSIXSHIFT keys, hence in `[0, 255]`;
the product constraint makes `X` one of the three. All three are small non-negative integers
(`X_L ∈ {0} ∪ [109, 143]`, `de` by the MT11 invariant), so `X = max`. Enumeration of
`X ∈ [-2, 420]` accepted exactly the honest value in 2,760 of 2,760 steps.

**MT7 sum, sign, zero flag.** `ds` is a bit by the invariant. `|V| < 2^30`. `z = 1` forces
`sum_abs = 0`, hence `V = 0`. `z = 0` with `V = 0` gives `0 = q·trunc + rem` with `q ≥ 2^23`,
impossible. A wrong sign gives `sum_abs = p - |V|`; then `sum_abs·lift ≡ p - |V|·lift ≥ p - 2^53`,
which cannot equal `q·trunc + rem < 2^33`. `sum_abs` needs no range check of its own.

**MT8 width.** `q_hi ∈ [128, 255]` from the unshifted and the shifted RC16 together (upstream's
MB7 pattern), `rem ∈ [0, trunc)`, so `|V|·lift ∈ [2^23·trunc, 2^24·trunc)`, which holds for exactly
one width in `[1, 32]`.

**MT9 rounding.** `ru = 1` needs `2 rem - trunc ≥ 0`; `ru = 0` needs `trunc - 1 - 2 rem ≥ 0`. A tie
(`2 rem = trunc`) admits only `ru = 1`: half away from zero on the magnitude.

**MT10 carry.** `c·(2^24 - q - ru) = 0` and the inverse witness give `c = [q + ru = 2^24]`.

**MT11 output and the accumulator invariant.** Claim: every `acc_in` and every step output is
`(0,0,0)` or `(bit, R ∈ [86, 254], D ∈ [2^23, 2^24))`. Base: first-row constraint. Step with a
live lane: `X ≥ 109`, width ≥ 1, so `R = X + width - 24 + c ≥ 86`; `R ≤ 254` by the guard;
`out_sig = q + ru - 2^23 c ∈ [2^23, 2^24)`. Step without a live lane: both lane terms are 0
(`x = 0` gives `Y = 0`), `X = de`, `P_d = 1`, `W = D`, so the output is the input. Hence `R ≤ 0`
cannot be proven or needed, matching the PIP, and the one-sided `RC16(254 - out_exp)` is enough.
The enumeration of `(sign, z, width ∈ [0, 34], ru, c)` accepted only the honest tuple in every
non-zero step (2,570 of 2,570) and only `z = 1, sign = 0` in zero steps (`r5`).

**MT12 chaining.** Plain cyclic constraint `acc_in' = (1 - is_cell_final)·out`; row 0 anchored to
0; the last row is cell-final by the schedule (MS3 with row 0's `cell_step = 0`). Step 1 reads step
0's `out_*` columns directly. `acc_in ± 1` was rejected in 35,751 of 35,751 trials.

**MT13 encode.** `word = 2^31 s + 2^23 R + D - 2^23 (1 - z)` under `is_cell_final`, limbs RC16; the
right side is below `2^32`, so the limbs are unique. Exported under
`is_cell_final·(1 - is_padding)`.

**Operand binding.** The tuple `(BASE + 32·CELL_STEP + 2i, c_{2i} + 2^8 c_{2i+1}, λ_{2i}, λ_{2i+1})`
has a key that is an affine function of schedule columns and the instance constant; the codes are
bytes (MT1), so the packing is injective. A pair never straddles a lane. Product `i` belongs to
lane `i / 8` and step `i / 16` by column position. Swapping two products between lanes was rejected
by the operand mirror in 69,174 of 69,174 effective trials. This relies on InputQuant's looked side
(`input_quant_stark/ctl.rs:139-171`), unchanged from B200.

**MT14–MT16 census.** `E_CELL - binade_j ∈ [0, 255]` for all products and `E_CELL ≥ R + 12` for
every non-zero step output, constant over the cell: `E_CELL ≥ e(M) + 139`. `grid_L ≥ E_CELL` and
`grid_L ≥ anchor_L + 128` for a live lane, with `anchor_L` the lane's true maximum (MT3) and
`anchor + 128 = M_L - 10 + 157`. So `grid_L ≥ E_GRID` of the PIP, upper side unbounded. A non-skip
claim needs `λ_a + λ_b - 128·grid_L - 45952 ∈ [0, 2^16)`; all terms are below `2^24`, so there is
no wrap, and it implies the PIP's non-skip condition at the true grid. `NZ = 0` (no certificates)
needs `E_CELL = 0`, which needs every product binade 0 and every step output zero: exactly the
case in which the PIP says nothing is skippable. The count is a running sum of bits, reset at cell
starts. Direction: a dishonest prover wants fewer skips; every dishonest value available (larger
`E_CELL`, larger grid, `skip = 1`, `NZ = 1` in a zero cell) adds skips. Under-counting was rejected
in all 91,984 effective targeted attempts (`r8`), with the grids, flags and running count repaired.

## Method and coverage

Harness: `/tmp/tensix-review/review.rs` (copy of the file compiled inside a scratch export of the
tree at `/tmp/tensix-review/tree`). It calls the module's real `eval_packed_generic` on
`(row, next row)` frames including the cyclic wrap, the real `matmul_tensix_lut_lookups` inventory
against native table mirrors, and a native mirror of the operand channel. The specification side is
my own transcription of the PIP pseudocode (`mod spec`), sharing no code with `stark.rs` or
`tests.rs`. A dishonest witness generator re-witnesses one cell from the constraint list with
overridable prover decisions at one row and repairs every dependent column (products, sums, terms,
remainders, limbs, normalisation, outputs, the rest of the cell, the cell word, `E_CELL`, grids,
skip flags, running count).

| Test | What | Result |
| --- | --- | --- |
| `r1` | TENSIXALIGN mirror vs PIP on 2,322,576 rows; TENSIXSHIFT 256 rows; `step_bits` vs PIP on 2,000,000 random steps with arbitrary accumulators; PIP transcription vs 48 step and 58 cell model vectors | equal |
| `r2` | 23 honest traces (1,144 cells, 5,422 steps; k = 32…1024; padded and unpadded): checker accepts; my generator equals the module's column for column; cell words and census (grids and counts) equal the PIP transcription | equal |
| `r3` | 1,583,063 single-column mutations (8 values per column, incl. `+(p-1)/2`, `+2^32`) on 565 rows incl. padding | accepted only the F5 columns |
| `r4` | 3,000,000 random trials, 50 cheat kinds, 1 to 3 cheats per trial, dependants repaired | 0 wrong outputs; 37,503 accepted witnesses, all differing only in F5 columns |
| `r5` | 1,380 rows: all `(anchor, live)`, all `X`, all `(sign, z, width, ru, c)`: 3,574,200 candidates | only the honest decision accepted |
| `r6` | 21,055,280 term remainders over the field | only the Euclidean floor admissible |
| `r7` | every row of every trace: 6 rounding modes per term, value ±1, final tie down / to even, `ru`, `c`, width ±1, `q` ±1, `X` ±1, anchor ±1, second-largest anchor, lane declared empty, `A_j` ±1: 439,182 trials | 0 accepted |
| `r8` | every cell: `E_CELL`, grid, `NZ`, each true skip flag, running count lowered: 92,170 trials (186 no-ops) | 0 accepted |
| `r9` | F1 | accepted (finding) |

Events present in the honest traces, so that the alternatives above were effective and not
no-ops: lane-term exact ties 128, accumulator-term ties 18, final ties 138, carries 69, steps
cancelling to zero from non-zero inputs 119, cancelled live lanes 111, empty lanes 854, vanished
products 7,777, product ties 3,218, steps where `X = de` 2,795 and `X = X_L` 2,405, negative
outputs 2,491. Effective (non-no-op) tie alternatives in `r7`: lane term 128, accumulator term 18,
final 138 (toward zero) and 38 (to even); all rejected.

## DESIGN.md §12, claim by claim

1. **Term integrality — confirmed, and none of the three value range checks can be dropped.** The
   stated ±1 attack is right: with equal `P`, taking `r'_a + r'_b` 2P lower moves `Y_a + Y_b` by 1.
   A stronger attack exists if a single `Y` is left unranged, because MT8's `lift` makes
   `sum_abs = L / lift` a legitimate field value: with `P = 2^29` and width 1 (`lift = 2^23`) the
   prover needs `2^7 (L - 2^23 k) = N - r'` for some `r' ∈ [0, 2^30)`, which is solvable for
   about `2^23` values of `L`: an almost arbitrary significand. So "a proof that one may be
   dropped" should not be attempted for `Y` or `W`.
2. **Width exactness — confirmed.** Example for the rejected alternative: `|V| = 2^25 - 2`. Honest
   width 25: `q = 2^24 - 1`, `rem = 0`, result `2^25 - 2`. A rounded sandwich at width 26 gives
   `round((2^25 - 2)/4) = 2^23`, in `[2^23, 2^24]`, result `2^25`.
3. **Field margins — confirmed, bound sharpened** (F4.3). Largest magnitudes: `2P·Y < 2^58 + 2^46`;
   `sum_abs·lift < 2^53`; `q·trunc + rem < 2^33`; census keys below `2^24`. The MT3 chain wraps but
   is only tested for zero. The one place where a field value is not small, a wrong `sum_sign`, is
   excluded by MT8 (above).
4. **Codes 0x7F/0xFF — confirmed as stated; see F1.** I recommend the alternative the author lists.
5. **Flush/overflow — confirmed and sharpened** (`R ∈ [86, 254]` provable from the constraints;
   `R ≤ 160` reachable). The extra `RC16(out_exp - 1)` is unnecessary.
6. **Census direction — confirmed.** `e(Z_L) ∈ {M_L, M_L + 1}` holds because `qa·qb ∈ [64, 225]`.
7. **Strip products — policy, not reviewed.**
8. **Unverified pieces — agreed; see F2.**

## Lookup tables

- TENSIXALIGN: key → row is a function, 36 slots are exactly what honest rows need (a zero product
  in a lane with anchor 35 uses slot 35; live products use at most 34), slots ≥ 13 are zero for
  every pair. See F1, F2.
- TENSIXSHIFT: function of the key; honest keys are at most 254.
- WIDTH32: upstream rows are keys `[1, 32]` with `(2^max(W-24,0), 2^max(24-W,0))`
  (`luts/stark.rs:150-156`, `346-349`), the same statement B200 uses. Used inside its range.
- BYTES2: pairs in `[0,256)^2`; used for two independent differences. Inside its range (F6).
- RANGE16: 98 uses. The scaled uses are sound for the reason upstream documents for B200
  (`matmul_b200_stark/ctl.rs:102-107`); the one limb whose own value matters (`normalized_hi`) has
  the unshifted companion.

## Not checked

- TENSIXALIGN and TENSIXSHIFT as committed AIRs, the LUT channels, CTL balance, prove/verify, the
  recursive wrapper beyond the existing `test_stark_circuit_constraints`.
- starky's lookup argument and filter handling; the shared schedule MS1–MS14 (read, kept honest in
  the repair search; the single-column sweep did include its columns); InputQuant's binding of
  codes and λ and the range `λ ≤ 54207`; XorFold's budget gate.
- Cheats at two different rows of one cell at once (the repair search cheats at one row plus
  cell-wide census values). The argument for locality is that every row constraint is checked on
  every row and the accumulator chain is pinned.
- Geometries with `k ≥ 1024` beyond one 4-cell trace; the degree ladder; performance.
- Whether the PIP's model matches silicon, and the policy constants.

## Files

- This review: `/tmp/tensix-review/REVIEW-1.md`
- Harness: `/tmp/tensix-review/review.rs` (drop into `matmul_tensix/`, add `#[cfg(test)] mod review;`)
- Logs: `/tmp/tensix-review/logs/r1.log … r9.log`
- Scratch tree and build: `/tmp/tensix-review/tree`, `/tmp/tensix-review/target`

Run:

```sh
cd /tmp/tensix-review/tree/zk-pow
CARGO_TARGET_DIR=/tmp/tensix-review/target TENSIX_MODEL_VECTORS=tensix/vectors/model_vectors.txt \
REVIEW_TRIALS=3000000 REVIEW_ENUM_CELLS=60 nice -n 15 cargo test --release --offline \
  --features tensix_skeleton --lib -j 4 matmul_tensix::review -- --nocapture --test-threads=1
```
