# Tensix matmul AIR — design

Status, in a local branch of upstream `fp8-scheme` at `43a6e5f5` (branch `tensix-device` at
`eb33a7b7`, exported as `patches/tensix-device.diff`): the Tensix device is implemented in the
plaintext verifier and in the STARK. The matmul AIR (MT1–MT16), its two committed lookup tables
and its lookup inventory are wired into the batch driver, the cross-table lookups, the
consistency checks and the two-stage recursive wrapper; wrapped Tensix proofs are produced and
verified within the existing recursion budget (§10). Four adversarial reviews found no accepted
wrong witness and no soundness break (`SOUNDNESS.md`, `reviews/`). Tensix is not enabled: it is
not in the pinned verifier cache, and a device-4 statement is rejected (§10, §11).

The module files in `matmul_tensix/` here are the early skeleton at `a4544d5a`, the code R1 and
R2 reviewed. They are kept because the reviews and the build record of §10 refer to them; they
compile only against `43a6e5f5` with a local feature gate. The current module, together with the
code it now depends on (`circuit/luts/tensix.rs` holds the row functions), is in the patch.

Device constants (owner's choice): **main proposal** = Hopper's constants (`lg2_delta = 0`,
`downscale_g = (0.105, 0.105)`, `sigma_encoding_offset = 14`, `liveness_code_shift = 384`) with
`fp8_window_bits = 10` and the **exact lane-anchor census**. **Alternative** = `δ = 2` with the
magnitude-form lane census (the previous implementation of this skeleton); §5 lists what it would
change back.

Normative model: `pip-9999.md`, section `MatMul_TENSIX`; census: section "Jackpot policy
census". Reference replay: `tensix_replay.rs`. Upstream module mirrored: `matmul_b200_stark`.

Files of the skeleton (this directory):

| File | Lines | Content |
| --- | ---: | --- |
| `matmul_tensix/mod.rs` | 15 | module, re-exports |
| `matmul_tensix/columns.rs` | 193 | column views, counts, layout test |
| `matmul_tensix/stark.rs` | 935 | native model in AIR terms, trace generation, constraints, `Stark` impl |
| `matmul_tensix/ctl.rs` | 315 | operand / cell-result CTL halves, LUT inventory, inventory test |
| `matmul_tensix/tests.rs` | 889 | replay port, vectors, constraint/lookup/census/degree tests |
| `policy_lane_anchor_grids.py` | 79 | writes `tensix_policy.py`'s `lane_anchor` grids for the Rust cross-check (still used by the branch) |

On the branch the module has `mod.rs`, `columns.rs`, `stark.rs` (constraints and per-group
soundness notes), `ctl.rs`, `witness.rs` (direct column fill), `forgery.rs` (test-only) and the
test files `tests.rs`, `prove_tests.rs`, `review_tests.rs`, `fuzz_tests.rs`; the column layout,
constraint set and lookup inventory below are unchanged from the skeleton.

## 1. Row layout: one row = two STEPs (32 products)

A row holds four 8-product lanes; lanes 0–1 are step 0, lanes 2–3 are step 1. Step 1 reads
step 0's output columns in the same row; step 0 reads the previous row's step-1 output through
three copy columns (`acc_in_*`), reset to +0 at cell starts. `k/32` rows per cell, as B200.

Why not one row per STEP (16 products):

- **Trace height ladder.** Matmul rows are `h·w·k/32` on B200. Over the allowed envelope
  (`h·w ≤ 2048`, `(h+w)·k ≤ 2^22`, `k ≤ 2^16`, `32 | k`) the maximum is 2,935,296 rows
  (`42 × 48 × 46592`), padded to 2^22, the top of `V4_REACHABLE_DEGREE_BITS`. One row per step
  needs 5,870,592 rows there, beyond the ladder: `trace_padded_height` panics. Fixing that needs
  a 2^23 stop (larger recursion circuit) or a tighter TENSIX tile envelope.
- **Columns.** Per 32 products: one-step rows ≈ 2 × 197 = 394 columns·rows; two-step rows 375.
  Two-step rows are about 5 % smaller in area and need half the rows.
- **Shared code.** With 32 products per row, the shared schedule
  (`eval_matmul_schedule_constraints`, which hard-codes `K = ROWS_PER_CELL · 32`), the
  `ROWS_PER_CELL = k/32` public input, the operand CTL key `BASE + CELL_STEP·32 + i`,
  `consistency.rs`'s `32 · rows` multiplicity assertion, and the driver's ladder-envelope test all
  apply unchanged. One row per step would parametrise all of them by group width.
- The r = 32 noise product `E·Fᵀ` is verifier-recomputed natively (`api/utils.rs`
  `Device::matmul_fp8`), not proven in this AIR; it needs only the native TENSIX arm.

Cost of the choice: 375 columns per row against 310 (B200) and 339 (H100).

## 2. Columns (375)

Frames: `E_j = Ea + Eb + 19 ∈ [1, 35]` (0 = zero product); lane anchor in the same frame;
`X_L = anchor + 108·live` equals the PIP's lane exponent (0 for an empty lane); `X`, `de`,
`out_exponent` are FP32 exponent fields. Binades are `floor(log2|x|) + 139` as upstream.

| Group | Name | Count | Range / meaning |
| --- | --- | ---: | --- |
| Schedule | `is_cell_final … col_carry_inv` | 11 | identical to B200 (MS1–MS14) |
| Product ×32 | `operand_codes_a`, `operand_codes_b` | 64 | E4M3 codes, via operand CTL, pinned by TENSIXALIGN |
| | `aligned_products` | 32 | signed `A_j`, `|A_j| ≤ 3600` (at codes `0x77 × 0x77`, `q = 15`) |
| | `product_exponents` | 32 | `E_j ∈ {0} ∪ [1, 35]` |
| | `product_binades` | 32 | `{0} ∪ [121, 156]` |
| Lane ×4 | `anchor` | 4 | `[0, 35]` |
| | `live` | 4 | bit |
| | `attainment[3]` | 12 | chain products of `anchor − E_j` |
| | `grid` | 4 | lane `E_GRID_L = max(M_L − 10, e(M) − 18) + 157` |
| Lane term ×4 | `shift_power` | 4 | `2^min(X − X_L, 29)` |
| | `value_lo/hi` | 8 | `Y_L + 2^28 < 2^29` (16 + 13 bits) |
| | `remainder_lo/hi`, `remainder_bound_lo/hi` | 16 | `r' < 2P ≤ 2^30`, `2P−1−r'` (16 + 14 bits) |
| Acc in | `acc_in_sign/exponent/significand` | 3 | step 0's incoming FP32 triple |
| Step ×2 | `acc_term` (TermView) | 14 | as lane term, for `W` |
| | `common_exponent` | 2 | `X` |
| | `sum_sign`, `sum_abs`, `sum_is_zero` | 6 | `V`: bit, `≤ 488,636,415 < 2^29` (not range-checked; implied by MT8), bit |
| | `sum_width`, `truncation_power`, `lifting_power` | 6 | WIDTH32 triple; reachable width `≤ 29` |
| | `normalized_lo/hi` | 4 | `q ∈ [2^23, 2^24)` (16 + 8 bits) |
| | `normalized_remainder` | 2 | `< trunc ≤ 2^5` |
| | `round_up`, `round_slack` | 4 | bit, `< 2^5` reachable (RC16 admits more) |
| | `round_carry`, `carry_slack_inverse` | 4 | bit, field inverse |
| | `out_sign`, `out_exponent`, `out_significand` | 6 | FP32 triple, +0 = (0,0,0) |
| Result | `cell_result_f32_lo/hi` | 2 | 16-bit limbs |
| Census | `e_cell`, `cell_nonzero` | 2 | `e(M) + 139`, bit |
| | `lambda_a`, `lambda_b`, `skip_flag` (×32) | 96 | from InputQuant; bit |
| | `cell_skips` | 1 | running count |
| **Total** | | **375** | asserted in `columns.rs` |

The ranges for `value_*` and `remainder_*` are those of canonical limbs. The scaled RC16 checks on
the high limbs bound the recomposed integers, not the limbs: `Y + 2^28 < 2^29 + 57344` and
`r', b < 2^30 + 49152` (reviews, `SOUNDNESS.md` MT4).

Verifier-known columns: 0. Public inputs: B200's `[k/32, w, h·w, h·k]`.

## 3. Constraints

Degrees from an evaluator that counts constraint degrees (`constraint_census_by_degree`):

| Kind | deg 1 | deg 2 | deg 3 | total |
| --- | ---: | ---: | ---: | ---: |
| all rows | 6 | 195 | 26 | 227 |
| first row | 10 | – | – | 10 |
| transition | 2 | 4 | – | 6 |
| **Tensix total** | | | | **243** |
| B200 (same counter) | 11 | 159 | 23 | 193 |
| H100 (same counter) | 15 | 191 | 52 | 258 |

Max degree 3 (also checked with `starky::stark_testing::test_stark_low_degree`). All are
implemented in `stark.rs`; none is a stub. Notation: `z_s` = `sum_is_zero` of step `s`,
`(ds, de, D)` = `acc_in_*` for step 0 and step 0's `out_*` for step 1,
`P` = `shift_power`, `Y = value_lo + 2^16 value_hi − 2^28`, `r'`, `b` the remainder and bound.

| # | Constraint (per instance) | Inst. | Deg |
| --- | --- | ---: | ---: |
| MT0 | shared schedule MS1–MS14 (B200, unchanged) | – | ≤3 |
| MT1 | `is_padding · E_j = 0` | 32 | 2 |
| MT2 | `live(1−live)=0`; `(1−live)·anchor = 0` | 4×2 | 2 |
| MT3 | `att0 = f0 f1 f2`; `att_n = att_{n−1} f_{2n+1} f_{2n+2}`; `att2 · f7 = 0`, `f_j = anchor − E_j` | 4×4 | 3,3,3,2 |
| MT4 | `2·(2^13·Σ_{j∈L} A_j) + P = 2P·Y + r'`; `r' + b + 1 = 2P` | 4×2 | 2,1 |
| MT5 | `2D + P_d = 2P_d·W + r'_d`; `r'_d + b_d + 1 = 2P_d` | 2×2 | 2,1 |
| MT6 | `(X − X_a)(X − X_b)(X − de) = 0` | 2 | 3 |
| MT7 | `sum_abs = (1−2 sign)(Y_a + Y_b + (1−2ds)W)`; sign, z bits; `z·sum_abs = 0`; `z·sign = 0` | 2×5 | 3,2,2,2,2 |
| MT8 | `(1−z)(sum_abs·lift − q·trunc − rem) = 0` | 2 | 3 |
| MT9 | `ru` bit; `z·ru = 0`; `(1−z)(slack − ((2ru−1)(2rem−trunc) + ru − 1)) = 0` | 2×3 | 2,2,3 |
| MT10 | `c` bit; `z·c = 0`; `c(q + ru − 2^24) = 0`; `(1−c)((2^24 − q − ru)·inv − 1) = 0` | 2×4 | 2,2,2,3 |
| MT11 | `(1−z)(out_exp − X − width + 24 − c)`; `(1−z)(out_sig − q − ru + c·2^23)`; `(1−z)(out_sign − sign)`; `z·out_* = 0` | 2×6 | 2 |
| MT12 | `acc_in'_* = (1 − is_cell_final)·step1.out_*`; first row `acc_in_* = 0` | 3+3 | 2,1 |
| MT13 | `is_cell_final(lo + 2^16 hi − 2^31 sign − 2^23 out_exp − out_sig + 2^23(1−z₁)) = 0` | 1 | 2 |
| MT14 | `(1−final)(e_cell' − e_cell) = 0`; NZ bit; `(1−NZ)e_cell = 0`; `(1−NZ)grid_L = 0` | 7 | 2 |
| MT15 | `skip` bit; `is_padding·skip = 0`; `(1−NZ)·skip = 0` | 32×3 | 2 |
| MT16 | `cell_skips` anchor / reset / accumulate (as B200 MB16) | 3 | 1,2,2 |

Lookup-borne facts (`ctl.rs`, 154 instances per row):

| # | Lookup | Inst. | Statement |
| --- | --- | ---: | --- |
| MT1 | TENSIXALIGN(`a + 2^8 b + 2^16(anchor_L − E_j)`; `A_j, E_j, a, b, binade_j`) | 32 | product decode + rounding; key domain ⇒ `anchor ≥ E_j` |
| MT2 | RC16(`anchor − live`) | 4 | `live = 1 ⇒ anchor ≥ 1`; excludes the `0x7F`/`0xFF` rows (§12.4) |
| MT4 | TENSIXSHIFT(`X − anchor − 108 live`; `P`) | 4 | `X ≥ X_L`, `P = 2^min(n,29)` |
| MT5 | TENSIXSHIFT(`X − de`; `P_d`) | 2 | `X ≥ de` |
| MT4/5 | RC16 on `value_lo`, `2^3 value_hi`, `r_lo`, `2^2 r_hi`, `b_lo`, `2^2 b_hi` | 6×6 | term integrality and remainder range |
| MT8 | WIDTH32(`width`; `trunc, lift`) [1−z] | 2 | `width ∈ [1, 32]` |
| MT8 | RC16 `q_lo`, `q_hi`, `2^9(q_hi − 128)` [1−z], `rem`, `trunc − 1 − rem` [1−z] | 2×5 | `q ∈ [2^23, 2^24)`, `rem < trunc` |
| MT9 | RC16(`round_slack`) [1−z] | 2 | wrong branch wraps negative |
| MT11 | RC16(`254 − out_exp`) | 2 | no overflow encoding |
| MT13 | RC16 `f32_lo`, `f32_hi` | 2 | 32-bit word |
| MT14 | BYTES2(`e_cell − binade_{2i}`, `e_cell − binade_{2i+1}`) | 16 | `E_CELL ≥` every product binade |
| MT14 | RC16(`grid_L − e_cell`) | 4 | `E_GRID_L ≥ E_CELL` |
| MT14 | RC16(`grid_L − anchor_L − 128·live_L`) | 4 | `E_GRID_L ≥ M_L − 10 + 157` for a live lane |
| MT14 | RC16(`e_cell − out_exp − 12`) [1−z] | 2 | `E_CELL ≥` step outputs (binade `R + 12`) |
| MT15 | RC16(`λa + λb − 128 grid_L − 45952`) [NZ(1−skip)] | 32 | non-skip certificate per product |

Totals: TENSIXALIGN 32, TENSIXSHIFT 6, WIDTH32 2, BYTES2 16, RC16 98 (B200: 112 instances).

## 4. Gadgets and tie rules

- **Per-product rounding (round half away, vanish from shift 13).** Served whole by
  TENSIXALIGN, the B200ALIGN pattern: key `(code_a, code_b, shift)`, value the signed rounded
  product. Neither B200ALIGN nor PRODALIGN15 can be reused: both truncate, use unnormalised
  subnormal significands and other frames. Product exponents use bias 19 so that a zero product
  in a live lane has key shift `anchor − 0 ≤ 35`: 36 slots instead of 72 (B200ALIGN) or 143.
- **Lane max.** B200's technique: claimed anchor, `≥` from the LUT key domain (no negative
  slots), `≤` from the vanishing-product attainment chain, zero sentinel self-defeating. An
  empty lane has anchor 0; `live` (MT2) maps it to `X_L = 0` as the PIP requires, which matters
  because `X = max(X_0, X_1, de)` with small accumulators (`de` can be 86).
- **Common exponent.** Same technique over three terms: TENSIXSHIFT key domains give `X ≥` each,
  one degree-3 product gives attainment.
- **Three-term add with nearest rounding.** H100's `PromotionView` is a two-input RNE add with
  near/far paths. Tensix needs three separately rounded terms and a different final tie rule, so
  the skeleton generalises the pieces instead of reusing the view:
  - lane terms: `Y = floor((2x + P)/2P)`, `x = 2^13 S_L` signed. This is the PIP's signed
    floor of half-up, i.e. **ties toward +∞**, with one Euclidean identity and no case split
    (`P = 1` gives `Y = x`).
  - accumulator term: the same identity on the magnitude `D`, sign applied after:
    **ties away from zero**.
  - final rounding: B200's exact floor normalisation (`q ∈ [2^23, 2^24)` proves the width),
    then a round-up bit `[2 rem ≥ trunc]` on the magnitude, **ties away from zero**, and H100's
    carry-with-inverse pattern for `q + 1 = 2^24`.
  - Shift caps: `|x| < 2^28` and `D < 2^24`, so `P = 2^min(n, 29)` gives the PIP's
    `min(n, 31)` result for every reachable lane sum. The cap has no margin: `2^min(n, 28)` is
    wrong at `S_L = −28800`, `n = 29` (`−1` instead of `0`). The condition to re-derive after
    any change of lane width, product range or lift is `max |S_L| · 2^13 < 2^(cap − 1)`.
- **Zero handling.** `V = 0 ⇒ +0`; a cancelled lane (`S_L = 0`) keeps its `X_L` because
  `X_L` comes from the anchor, not from the sum (vector `lane_cancel_raises_common_exp` passes).
  `R ≤ 0` and `R ≥ 255` are not modelled. Every accumulator in a trace is `(0,0,0)` or has
  `R ∈ [86, 254]` and `D ∈ [2^23, 2^24)` (induction over steps, `SOUNDNESS.md` MT11; the
  smallest `R` reached in randomized tests is 109, so 86 is valid but not tight), so MT11's
  one-sided guard `R ≤ 254` suffices and no check on `R ≥ 1` is needed; the native `step_bits`
  keeps the full PIP semantics for vector tests.

## 5. Policy outputs (main proposal: Hopper constants, exact lane anchor)

Census: `E_GRID_L = max(M_L − 10, e(M) − 18) + 157`, `M_L` = the lane's largest exponent sum
`Ea + Eb` over live products (the anchor the lane aligns to). In the AIR frame
`M_L = anchor − 19`, so `M_L − 10 + 157 = anchor + 128` (`LANE_ANCHOR_GRID_OFFSET`), and
`e(M) − 18 + 157 = E_CELL`. Hence `E_GRID_L = max(anchor + 128, E_CELL)` for a live lane and
`E_CELL` for an empty one (the M_L term is omitted, as zero magnitudes are in the PIP).

| B200 | Tensix |
| --- | --- |
| `lane_binades[32]` | `product_binades[32]`, now only for `E_CELL` |
| `e_cell` = `E_GRID` (Z = M) | `e_cell` = `e(M) + 139`, M over products and every step output |
| — | `lanes[l].grid`, one per 8-product lane, bounded by the lane's committed `anchor` |
| `skip_flag[32]` vs `E_GRID` | `skip_flag[32]` vs its lane's grid |
| `cell_skips`, `cell_nonzero`, λ via operand CTL | unchanged |

The anchor is pinned exactly (MT1 key domain, MT3 attainment), so `M_L` costs no new column.
Device constants outside the AIR: `lg2_delta = 0`, `sigma_encoding_offset = 14`,
`liveness_code_shift = 384`, `downscale_g = (0.105, 0.105)` — Hopper's — and
`fp8_window_bits = 10` (enters only `LANE_ANCHOR_GRID_OFFSET` and the plaintext policy). The skip
offset 45952 and `GRID_EXPONENT_BIAS = 157` are device-independent.

What the switch changed, against the earlier magnitude-form skeleton. It was not exactly one key:

- The bound moved from per product to per lane: 32 BYTES2 second keys
  `grid − binade_j − 8·NZ` became 4 RC16 keys `grid − anchor − 128·live`. The first BYTES2 keys
  (`E_CELL ≥ binade_j`) are still needed and are now packed two products per BYTES2 instance.
  Net lookups 166 → 154 (BYTES2 32 → 16, RC16 94 → 98).
- The `live` term is needed: an ungated `anchor + 128` would demand `grid ≥ 128` for an empty
  lane, above an honest `E_CELL` of 121–127, making honest traces unsatisfiable.
- Witness: grids from lane anchors instead of lane-max product binades.
- Unchanged: 375 columns, 243 constraints and their degrees, every AIR identity.

**Alternative (δ = 2, magnitude census `e(Z_L) − 10`)** would change back: MT14 lookups to 32
BYTES2 `(e_cell − binade_j, grid − binade_j − 8·NZ)` and drop the 4 anchor RC16 (offset
`18 − 10 = 8`); the grid witness to `max(max_j binade_j + 8, E_CELL)`; outside the AIR,
`lg2_delta = +1` (offset 15, liveness shift 512), `downscale_g = (0.2, 0.2)` and a new
`DownscaleThresholdTensix` table (§6). The earlier code was not kept; this paragraph specifies it.

Tests: `census_matches_policy_definition` recomputes `E_CELL`, every lane grid and `cell_skips`
independently (`M_L` from operand binades). `census_matches_python_policy_port` compares 1,392
lane grids and 36 skip counts with `tensix_policy.py`'s `lane_anchor` variant (W = 10) on the four
test tiles; with the magnitude (`lane`) variant's file instead, it fails, as it should.

## 6. LUTs

| Table | Status | Key | Values | Size |
| --- | --- | --- | --- | --- |
| TENSIXALIGN | new, committed | `a + 2^8 b + 2^16 s`, `s ∈ [0, 35]` | `A, E, a, b, binade` | 36 slots × 2^16 = 2,359,296 rows, folded to height 2^16 like B200ALIGN |
| TENSIXSHIFT | new, committed | `d ∈ [0, 255]` | `2^min(d, 29)` | 256, padded to 2^10 |
| RANGE16 | reuse | `[0, 2^16)` | – | 2^16 |
| BYTES2 | reuse | `([0,256), [0,256))` | – | 2^16 |
| WIDTH32 | reuse | `[1, 32]` | `2^max(W−24,0), 2^max(24−W,0)` | 32 |

TENSIXALIGN layout. Products `P = 16·qa·qb` are multiples of 16 below 2^12, so shifts 0..3 are
exact multiples of the shift-4 value and shifts 13..35 are 0. The table stores 9 aligned columns
(shifts 4..12), 3 decode columns and the key: 13 precommitted columns, plus 36 multiplicity
columns, 49 in total. B200ALIGN has 12 precommitted columns and 72 multiplicity columns. Rows for
operand codes `0x7F`/`0xFF` do not decode literally; they carry the exponent `2^32`, which no
trace can bind (§12.4).

Row functions are `stark::tensix_align_row` and `stark::tensix_shift_power` in the skeleton and
live in `circuit/luts/tensix.rs` on the branch, where they generate the tables and feed the
witness; the tests check every lookup instance of honest traces against them, and the committed tables are checked
exhaustively (all 2,359,296 TENSIXALIGN rows) against the replay. Not usable: POW2GB (cap 26 <
29, domain 64 < 255), POW2G (cap 14). FP32TOOLS operation 2 (domain `[0, 555]`, cap 35) would
avoid the new TENSIXSHIFT table at the cost of 3 extra columns per term (18 per row) and a 2^35
remainder.

Table list. TENSIX uses B200's list in B200's order with three substitutions: B200ALIGN →
TENSIXALIGN, POW2GB → TENSIXSHIFT, `DownscaleThreshold` → `DownscaleThresholdH100`. As a set it
is H100's list minus {PRODALIGN15, WIDTHNORM, POW2G} plus {TENSIXALIGN, TENSIXSHIFT, WIDTH32}.
Once a setup is pinned, the order is consensus-relevant. Until then, default tests pin the table
list order against B200's, SHA-256 digests of the committed TENSIXALIGN and TENSIXSHIFT contents,
the matmul column layout and the matmul lookup inventory in push order.

Setup cost, measured: committing the whole TENSIX table list takes 1.80 s (B200 1.43 s); the
precommitted tables hold 12,795,520 field elements (B200 12,924,800; H100 13,187,328).
TENSIXALIGN pads to 2^16 like B200ALIGN and TENSIXSHIFT to 2^10; neither needs a new
trace-height ladder stop.

**Downscale threshold: Hopper's `DownscaleThresholdH100` can be used unchanged (read from the
code, not inferred).** Its rows are generated at `luts/stark.rs:242-256` from
`noise_coverage_row_parameters(device, 32768 + key, 256 + sigma_encoding_offset + slot)`, and
that function (`unpredictability.rs:709-733`) reads the device only through `lg2_delta()` and
`downscale_g()`. With TENSIX equal to H100 in all three, the table contents are identical, so
`scale_stark/ctl.rs:538-541` maps TENSIX to `DownscaleThresholdH100`; `DownscaleRewrite` is keyed
by `sigma_encoding_offset` (`input_quant_stark/ctl.rs:712`) and is shared anyway. Not checked:
that the in-scheme `sigma` encodings of TENSIX rows stay inside the table's six slots — that
follows from the identical `lg2_delta` but was not run.

## 7. Cross-table links

- **InputQuant → Matmul (operand codes + λ).** Looking half `ctl_operand_codes_looking_matmul_tensix`
  is B200's: 16 pair instances per side, key `BASE + CELL_STEP·32 + 2i`, filter `1 − is_padding`.
  Looked side and multiplicities unchanged.
- **Matmul → XorFold (cell result + census).** `ctl_cell_results_looked_matmul_tensix`, as B200.
  XorFold's budget gate `k·h·w/20` is unchanged.
- **Policy.** λ arrives on the operand channel; InputQuant computes it with
  `sigma_encoding_offset(TENSIX) = 14` (as H100). Scale reuses `DownscaleThresholdH100` (§6).
- **LUT channels.** `matmul_tensix_lut_lookups` (154 per row) returns upstream's
  `Vec<LutLookup>`; every instance is registered on its table's channel, and an assertion in the
  channel assembly checks that no lookup is dropped (Tensix batch: 637 instances).

All of these are wired on the branch; the binding arguments are `SOUNDNESS.md` XR1–XR4.

## 8. Files outside the module that need a TENSIX arm

Upstream at `43a6e5f5`, non-test code unless noted. The branch has an arm at each site except the
verifier-cache entry: the `Device::ALL` users (`build_cache`, the cache's device check, the Go
binding) still list H100 and B200 only.

| File:line | What |
| --- | --- |
| `api/public_params.rs:153-160` | `Device` enum, `ALL` |
| `api/public_params.rs:164-184` | `lg2_delta` (0), `fp8_window_bits` (10) |
| `api/public_params.rs:204-209` | `downscale_g` (0.105, 0.105) |
| `api/public_params.rs:212-221` | `TryFrom<u8>` (value 4, provisional) |
| `api/utils.rs:39-43` | `Device::matmul_fp8` → TENSIX replay (noise `E·Fᵀ`, plain verification) |
| `api/jackpot_policy.rs:304-336` | census arm: per-lane `grid_exponent_from_binades(TENSIX, M_L, e(M))`, M over steps |
| `api/jackpot_policy.rs:342` | `window_terms` (8 for TENSIX) |
| `circuit/ctl.rs:92-95` | `known_column_count` |
| `circuit/ctl.rs:109-128` | LUT counts, `num_all_tables`, `lut_for_device` (becomes 3-way) |
| `circuit/ctl.rs:136-161` | `lut_tables` order (B200's order with the substitutions of §6) |
| `circuit/ctl.rs:194-197`, `225-228` | channel halves, `lut_inventories` |
| `circuit/driver.rs:270-357` | `MatmulBackend` enum and its 6 methods |
| `circuit/driver.rs:939-940`, `1000-1001` | `prove!` / `verify!` table counts |
| `circuit/wrapper.rs:270-273` | `compile_verifier!` |
| `circuit/scale_stark/ctl.rs:538-541` | downscale threshold table selection (TENSIX → `DownscaleThresholdH100`) |
| `circuit/luts/mod.rs:71-180` | `LutTable::{TensixAlign, TensixShift}` |
| `circuit/luts/columns.rs:10-41`, `94`, `198` | slots, live rows, value columns, slot layout |
| `circuit/luts/stark.rs:50-54`, `188`, `367`, `514`, `538-551` | generation and AIR dispatch |
| `circuit/luts/witness.rs:142` | slot folding of the key |
| `circuit/consistency.rs:68-87`, `570-598`, `803-805`, `824-827` (test-only) | fixture arms |
| `api/embedded_cache.rs:15-16`, `circuit/circuit_utils.rs:78` | verifier setup cache entry |
| outside zk-pow: `node/blockchain/solve.go:16`, `miner/miner-base/src/miner_base/protocol.py:75` | device enums |

Device-generic code that picks up the constants automatically: `unpredictability.rs`
(`lambda`, `grid_exponent_from_binades`, `noise_coverage_row_parameters`),
`input_quant_stark/ctl.rs:712`, `scale_stark/ctl.rs:75,84`, `scale_stark/stark.rs:318,426,469`.
Tests that enumerate devices (`driver.rs:1227,1350,1360,1400,1543`, `wrapper.rs:723`, …) need a
third entry.

## 9. Trace size against B200 (16 × 16 tile; rows identical by construction)

| k | rows (padded) | B200 cells (310 col) | Tensix cells (375 col) | H100 (339 col) |
| ---: | ---: | ---: | ---: | ---: |
| 1024 | 8,192 (2^13) | 2.54 M | 3.07 M | 2.78 M |
| 4096 | 32,768 → 2^16 | 20.3 M | 24.6 M | 22.2 M |
| 16384 | 2^17 | 40.6 M | 49.2 M | 44.4 M |
| 65536 | 2^19 | 162.5 M | 196.6 M | 177.7 M |
| max tile 42×48×46592 | 2,935,296 → 2^22 | 1.30 G | 1.57 G | 1.42 G |

Main trace ratio 375/310 = 1.21. CTL auxiliary columns by starky's formula
(`ceil(appearances/2)` helpers per multi-appearance channel, × 3 challenges, plus one Z per
channel per challenge), estimated: B200 71 helpers + 6 Z → 231 columns; Tensix 93 + 7
→ 300 columns. Committed width per row about 541 (B200) against 675 (Tensix), ratio ≈ 1.25.
TENSIXALIGN adds 13 precommitted and 36 multiplicity columns of height 2^16 (B200ALIGN: 12 and
72).

Standalone proof of the matmul table, measured: consensus STARK configuration, 4 threads, on a
shared host (times are noisy); CTL auxiliary columns and LUT tables are excluded.

| Rows | Tensix prove | Tensix peak RSS | Tensix proof bytes | B200 prove (RSS) | H100 prove (RSS) |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 2^13 | 0.5–1.1 s | 0.13 GB | 489,006 | – | – |
| 2^19 | 23.4 s | 7.8 GB | 743,374 | 17.8 s (6.5 GB) | 19.0 s (7.1 GB) |
| 2^20 | 52.5 s | 15.6 GB | 811,286 | 43.6 s (12.9 GB) | 50.4 s (14.1 GB) |
| 2^21 | 82.7 s | 31.1 GB | 882,654 | 71.2 s (25.8 GB) | 84.1 s (28.2 GB) |

The 2^22 (max-tile) proof was not run; its peak RSS extrapolates to about 62 GB. At 2^22, trace
generation (5.55 s) and the full constraint and lookup check pass.

A standalone proof does not check lookups, so it says nothing about rounding direction or the
census. Two forgeries pass it and are stopped only by lookups: `round_up` flipped with its
dependants repaired (stopped by RC16 on `round_slack`), and `cell_skips` forged to zero (stopped
by the non-skip certificate lookup).

## 10. Integration and test record

What the branch wires, in addition to the module:

- Plaintext verifier: `Device::Tensix = 4`, `MatMul_TENSIX` (`api/utils.rs`), the lane-anchor
  census (`api/jackpot_policy.rs`), constants equal to Hopper's with `fp8_window_bits = 10`.
- Committed tables TENSIXALIGN (36 slots × 2^16) and TENSIXSHIFT (256 rows), the Tensix table list
  (§6) and its setup commitment.
- The matmul backend in the batch driver (direct column fill, heights, public inputs), the operand
  and cell-result channels, the 154 lookups on their LUT channels, the consistency checks, and the
  Tensix arm of the two-stage recursive wrapper (device public input 4).
- Go and Python device enums with value 4, rejected with a message.

What it does not enable: `Device::ALL` is `[H100, B200]`, so `build_cache` builds no Tensix setup
and the pinned cache is unchanged. A device-4 statement is rejected with "no cached fp8 verifier
setup"; share-facing plain verification (the pool FFI and the Python binding) is gated on
`Device::ALL`; the node refuses to mine device 4. Wrapped Tensix proofs below use a setup built
explicitly in the test.

Wrapped proofs:

| | Tensix | B200 | H100 | Limit |
| --- | ---: | ---: | ---: | ---: |
| stage-1 recursion gates | 130,091 | 129,139 | 130,889 | 131,072 (2^17) |
| stage-2 recursion gates | 7,537 | 7,537 | 7,537 | 8,192 (2^13) |
| compact proof bytes | 61,182 | 61,182 | 61,182 | 62,000 |

Tensix has 981 gates of stage-1 headroom. The wrapper's row budgets are enforced in release
builds, so a larger circuit fails instead of silently moving to 2^18 rows.

Timings were taken with `bench_v4_prove` at integration head `eb33a7b7`, release build, on a
host with 8 cores / 16 threads, 8 proving threads, the same job for all devices (16 × 16 tile,
`k` = 2048). Sessions were interleaved in the order H100, B200, Tensix, Tensix, B200, H100, each
with one warm-up and five timed proofs, ten timed proofs per device. Two unrelated processes
used about 2.5 cores throughout. Commands, raw numbers and logs are in
[`measurements/README.md`](measurements/README.md).

| | Tensix | B200 | H100 |
| --- | ---: | ---: | ---: |
| wrapped proving, median (min–max) | 23.3 s (22.4–23.9) | 23.7 s (22.6–26.2) | 23.4 s (23.0–26.1) |
| verification, single thread | about 29 ms | about 24–25 ms | about 25 ms |
| compact proof bytes | 61,182 | 61,182 | 61,182 |
| peak RSS | about 12 GB | about 12 GB | about 12 GB |

A second job with `k` = 4096, one timed proof each: Tensix 23.8 s, H100 23.9 s; verification
39.9 ms and 31.1 ms. Proving time is the same for the three devices within the spread of the
run, and Tensix verification is a few milliseconds slower. At these sizes the cost is dominated
by the fixed-size recursive wrapping. A batch proof at the largest tile was not measured: no
existing entry point builds one for Tensix at a chosen geometry. An earlier run on a busy host
showed larger and ordered differences between devices, which this interleaved run does not
reproduce.

Verification through the embedded cache on the committed fixtures (`bench_v4_verify`, one
thread), two runs: Tensix 29.8 / 30.2 ms, B200 25.9 / 29.8 ms, H100 25.7 / 30.0 ms. These runs
used the build of the demonstration branch described below.

Existing devices: the two-device verifier cache rebuilt from the branch is byte-identical to the
one built from upstream (2,624,474 bytes), so the H100 and B200 circuits, lookup caps and
recursion setups are unchanged.

Test suite of `zk-pow` at the branch head `eb33a7b7`, release: 599 passed, 0 failed, 37 ignored
with default features, and 601 passed, 0 failed, 39 ignored with `embedded_cache`. The default
suite proves and verifies Tensix batch STARKs (round trip and tamper rejection, forgeries
rejected by lookups and by the operand channel) and runs the review harnesses in reduced form.
The ignored tests cover the recursion budget, wrapped proofs and the large randomized runs
(`SOUNDNESS.md`, "Randomized tests"); six of them were run at the head and pass: the recursion
budget, rejection of a wrapped Tensix proof under another device, the wrapped API round trip
with tampering, and the large tile differential, bound hunters and statement-level differential.
The two-device verifier cache rebuilt from the head is byte-identical to the one built from
upstream. How to apply the patch and run the tests: `patches/README.md`.

### Enablement demonstration (separate branch, not part of the patch)

A local branch `tensix/enable` on top of `tensix-device` adds Tensix to `Device::ALL` and to
the pinned verifier cache (`TENSIX-ENABLEMENT.md`; difference from the integration branch:
`patches/tensix-enable.diff`). The three-device cache is 3,936,707 bytes: the H100 and B200
entries are byte-identical to the two-device cache, and the Tensix entry (1,312,224 bytes) is
appended. A wrapped Tensix proof is accepted by the node-side entry point used for the other
devices (Go `VerifyCertificate` → FFI → cache verification); the Go test suite of `node/zkpow`
passes, and relabelling a proof as another device is rejected in every direction. The Python
binding proves and verifies a Tensix statement. The branch has no activation-height gate and is
not proposed as is.

### Skeleton build record

The record for the skeleton files in this directory, at `43a6e5f5`. `$PIP` is this proposal's
`tensix/` directory, `$W` the `zk-pow/` directory of a worktree at `43a6e5f5`.

```sh
mkdir -p $W/src/v4/circuit/matmul_tensix
cp $PIP/stark/matmul_tensix/*.rs $W/src/v4/circuit/matmul_tensix/
# local patch (3 lines, never committed):
#   Cargo.toml [features]:   tensix_skeleton = []
#   src/v4/circuit/mod.rs:   #[cfg(feature = "tensix_skeleton")] pub mod matmul_tensix;
cd $W
nice -n 19 cargo check --lib -j 6                              # baseline: ok, 22 s cold
nice -n 19 cargo check --lib -j 6 --features tensix_skeleton   # ok, no warnings
nice -n 19 cargo clippy --lib --tests -j 6 --features tensix_skeleton   # 0 findings in matmul_tensix
(cd $PIP/stark && nice -n 10 python policy_lane_anchor_grids.py /tmp/tensix_policy_grids.txt)  # 72 records
TENSIX_MODEL_VECTORS=$PIP/vectors/model_vectors.txt \
TENSIX_POLICY_GRIDS=/tmp/tensix_policy_grids.txt RAYON_NUM_THREADS=6 \
  nice -n 19 cargo test --lib -j 6 --features tensix_skeleton matmul_tensix -- --test-threads=3 --nocapture
```

Toolchain: rustc 1.99.1. Result: `14 passed; 0 failed` (about 1.4 s, dev profile). Tests:

| Test | Checks |
| --- | --- |
| `witness_matches_model_vectors` | 48 step vectors (native `step_bits`, also a literal replay port), 58 cell vectors through `generate_trace` + all constraints, the 65,536 single-product digest and 32 explicit pairs through the trace, the 131,072 random-step digest, the 16×16×4096 tile digest through the trace. Without the env var: the PIP's 6 inline vectors |
| `trace_cells_match_reference_replay` | 4 geometries (k 64…4096, padded and not, three byte families) vs the replay port |
| `honest_trace_satisfies_all_constraints` | every row incl. phantom rows and the wrap |
| `honest_trace_satisfies_all_lookups` | every one of the 154 instances on every row against native mirrors of all 5 tables |
| `tampered_cells_break_constraints`, `tampered_lookup_columns_are_caught` | 20 AIR-bound and 6 lookup-bound tampers detected; census anchors may be raised, not lowered |
| `census_matches_policy_definition` | `E_CELL`, every lane grid and `cell_skips` equal an independent lane-anchor census computation |
| `census_matches_python_policy_port` | 1,392 lane grids and 36 skip counts equal `tensix_policy.py` (`lane_anchor`, W = 10); skipped without `TENSIX_POLICY_GRIDS` |
| `constraint_census_by_degree`, `degree_is_at_most_three`, `circuit_constraints_match_native` | the table in §3; starky's degree and recursive-circuit checks |
| `col_map_is_the_identity_layout`, `lut_inventory_matches_documented_counts`, `ctl_halves_are_well_formed` | layout and inventory |

Negative controls fail as expected: tile digest replaced by zeros; policy file generated with the
magnitude (`lane`) census instead of `lane_anchor`. The standalone proofs of §9, the table checks
of §6 and the integration above were run on the branch; the reviews' harnesses are described in
`reviews/` and ported to the branch as tests.

## 11. Remaining work

Status as of 2026-12-08; everything below is in a local branch, not upstream.

| # | Item | Status |
| --- | --- | --- |
| 1 | LUTs: `TensixAlign`, `TensixShift`, setup commitment | Done: committed tables, checked exhaustively against the replay; contents pinned by digest |
| 2 | Device: enum value, constants, replay, census arm; Go and Python enums | Done; Tensix not enabled (§10) |
| 3 | Circuit integration: CTL arms and table order, driver backend and column fill, wrapper, consistency checks | Done (§10) |
| 4 | End to end: batch and wrapped proofs, recursion budget, CTL balance | Done for batch proofs in the default suite and wrapped proofs in ignored tests; the 2^22-row (max-tile) batch proof was not run |
| 5 | Soundness write-up and external review | `SOUNDNESS.md`; four reviews (`reviews/`), findings fixed on the branch. Out of scope: starky's lookup argument and the unchanged upstream tables |
| 6 | Verifier cache entry | Not in the patch: Tensix is not in the pinned cache, so a device-4 statement is rejected. A separate demonstration branch enables it (§10) |
| 7 | Statement-level differential for MoE (expert-parallel) jobs | Not done: the 330-case differential against the Python port does not include them |
| 8 | `λ ≤ 54,207` | A derived bound, not a constraint; the certificate key stays in range without it (`SOUNDNESS.md` MT15). Only the tight key figure 46,974 uses it |
| 9 | Constant changes after review (census form, `fp8_window_bits`, δ, g) | Waiting for review of the constants; local to MT14 lookups and, for δ ≠ 0, a threshold table |
| 10 | V4 miner kernel | Does not exist |
| 11 | Silicon evidence | One chip, one core, one firmware; the pinned-configuration probe run on silicon is pending |

## 12. Soundness risks and open questions

1. **Term integrality.** `Y`, `W` and the three remainders are range-checked as limbs. Without
   the `Y` limbs, two lanes with equal shifts could move `V` by ±1 through complementary
   remainder choices. Review 1 shows that none of the value range checks can be dropped: with
   one `Y` unranged, MT8's `lift` lets a prover reach an almost arbitrary significand.
2. **Width exactness.** MT8 uses B200's floor sandwich (`q ∈ [2^23, 2^24)` with `rem < trunc`)
   and rounds afterwards. Rounding the sandwich directly (`q ∈ [2^23, 2^24]`) is not sound: a
   value just below `2^(W−1)` can be accepted at width `W` with a different result.
3. **Field-size margins.** Largest magnitudes in identities: `2P·Y < 2^58 + 2^46` (the bound
   that tolerates aliased high limbs; `2^58` for canonical limbs), `sum_abs·lift < 2^52`,
   `q·trunc + rem < 2^32`, census keys below `2^24`; all far below the Goldilocks modulus, so the
   field equations are integer equations. Written up per group in `SOUNDNESS.md`.
4. **Codes 0x7F/0xFF.** TENSIXALIGN rows for them no longer decode literally: they carry the
   exponent `2^32`. Matching such a row forces `anchor = 2^32 + s` with `s ∈ [0, 35]`, and the
   AIR range-checks `anchor − live` to 16 bits (MT2), so a trace containing such a code fails a
   lookup. This argument depends on that range check staying; narrowing or removing
   `RC16(anchor − live)` has to re-check it.
5. **Flush/overflow.** Not modelled. Every accumulator is `(0,0,0)` or has `R ∈ [86, 254]` and
   `D ∈ [2^23, 2^24)` (both reviews; `SOUNDNESS.md` MT11), so MT11's guard on the top is enough
   and the optional `RC16(out_exp − 1)` is not needed. Reachable `R` is at most about 160; the
   smallest reached in randomized tests is 109, above the bound 86 the argument uses.
6. **Census direction.** As upstream, `E_CELL` and lane grids are lower bounds only; overstating
   adds skips and can only make a tile fail. The AIR now implements the owner's main proposal
   (Hopper constants, exact lane anchor), which is also the PIP's proposal; the calibration README
   records this decision in its §5 and keeps `δ = 2` as the alternative. If review picks another
   census or constants, the AIR has to follow exactly (the PIP notes a factor ≈ 2 in skippable
   count per binade of grid). The
   lane-anchor grid is never above the magnitude one (`e(Z_L) ∈ {M_L, M_L + 1}`), so it counts
   fewer or equal skippable summands.
7. **Strip products that vanish uncounted** (PIP Security Considerations) are a policy question,
   not an AIR one; the AIR proves the census as specified.
8. **Shift cap.** The cap 29 equals the PIP's `min(n, 31)` for every reachable lane sum but has
   zero margin (§4); cap 28 would be wrong.
9. **Unverified pieces.** Rounding direction and the census rest on the lookup argument in the
   integrated proof, which is starky's and was not reviewed. The max-tile (2^22-row) batch proof
   was not run. Cross-row and cross-table binding were reviewed (`SOUNDNESS.md` XR1–XR4).
