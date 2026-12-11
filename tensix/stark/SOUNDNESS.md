# Tensix matmul AIR — soundness notes

These notes state, per constraint group MT1–MT16 of `DESIGN.md` §3, what the group must enforce,
why its output is determined, and what that rests on; sections XR1–XR4 do the same for the
binding across rows and across tables. The arguments are taken from four adversarial reviews,
copied in `reviews/`:

- R1, `reviews/REVIEW-1.md`: mutation and repair attacks against the real constraint evaluator
  and native table mirrors, about 8.7 million dishonest witnesses.
- R2, `reviews/REVIEW-2.md`: each gadget as a small constraint system, every satisfying
  assignment of a scaled copy enumerated over a small prime field, integer arguments for the real
  widths, full-size exhaustive function checks against the Python replay.
- R3, `reviews/REVIEW-3.md`: cross-row and cross-table binding (schedule, boundaries, the operand
  and cell-result channels, the registered lookups, multi-row cheats), including a proof-level
  forgery.
- R4, `reviews/REVIEW-4.md`: the integration diff against upstream: existing devices, fail-closed
  handling of device byte 4, the plaintext verifier against the PIP, the consensus surface.

R1 and R2 reviewed `matmul_tensix` at `a4544d5a` (the files in `matmul_tensix/` here), R3 the
integrated branch at `999ad7ac`, R4 the whole diff at `18af358a`. None found an accepted wrong
witness or a soundness break. These are arguments plus enumeration and testing, not a
machine-checked proof.

Conventions. Field: Goldilocks, `p = 2^64 − 2^32 + 1`. Notation as `DESIGN.md` §3; STEP
quantities (`T_j`, `M_L`, `X_L`, `S_L`, `A_j`, `U_L`, `W'`, `V`, `t`, `f`, `R`, `E_GRID`) as in
`pip-9999.md`, section `MatMul_TENSIX` and "Jackpot policy census". "Full size" means real widths
and real field; "scaled" means R2's reduced model over a small prime, which catches mistakes in
the algebra but does not prove the full-size statement. "Function check" means the unique honest
witness was compared with the replay over a whole input domain; it does not test uniqueness.

## Facts used by several groups

Limb aliasing (R2, "Common facts"; R1 MT4/MT5). `RC16(c·hi)` with `c = 2^(16−w)` and no unscaled
companion does not bound `hi`, but it bounds the recomposition, since `2^16·hi = 2^w·k` with
`k < 2^16`. So `Y + 2^28 ∈ [0, 2^29 + 57344)` and `r', b ∈ [0, 2^30 + 49152)`. Aliased splits
re-split the same integer; nothing else reads the limbs.

Accumulator invariant (R1 MT11; R2 (I), (II)). Every `acc_in` triple and every step output is
`(0,0,0)` or `(bit, R ∈ [86, 254], D ∈ [2^23, 2^24))`. MT5, MT6, MT7, MT11 and MT13 use it. It
holds by induction over steps and therefore depends on MT11's zero path, MT12's reset and the
`R ≥ 86` argument together (R2 finding 2); a later edit to any of them has to re-check it. The
lower end 86 is what the argument needs and is valid, but not tight: the smallest `R` reached on
the datapath is 109 (randomized tests, below).

Changes since R1 and R2. TENSIXALIGN is a committed table (13 precommitted columns, 36
multiplicity columns, `DESIGN.md` §6); R1 and R2 checked the row function and a native mirror,
R3 the committed layout. Its rows for codes `0x7F`/`0xFF` carry the exponent `2^32` instead of a
literal decode (R1 F1 asked for an unmatchable exponent); see MT1 and MT2.

Standalone proofs. A proof of the matmul table alone excludes lookups. Two forgeries pass it and
are stopped only by lookups (MT9, MT15), so every statement below that names a lookup holds only
in the integrated proof, which now exists (`DESIGN.md` §10).

Consensus pins. Until a Tensix setup is in the pinned verifier cache, default tests on the branch
pin what that setup would commit to: SHA-256 digests of the committed TENSIXALIGN and TENSIXSHIFT
contents, of the matmul column layout (every field name and offset, in order) and of the matmul
lookup inventory in push order; the table list order is pinned against B200's list. A change to
any of them is a visible test failure (R4 §5).

## MT0 Schedule

Shared schedule MS1–MS14, unchanged from B200 (the same function, not a copy). It supplies
`is_cell_final`, `is_padding` and the operand key. R1 kept it honest in the repair search and
included its columns in the single-column sweep; R3 derived what it pins (XR1). Residual: none
beyond XR1.

## MT1 Products

Enforces: for product `j`, the PIP's `A_j` at shift `s_j = anchor − E_j`, the exponent
`E_j = T_j + 19` (0 for a zero product) and the exact product binade; zero products on padding
rows.

Columns: `operand_codes_a/b`, `aligned_products`, `product_exponents`, `product_binades`, all
values of one TENSIXALIGN lookup with key `a + 2^8 b + 2^16 (anchor − E_j)`. Constraint
`is_padding · E_j = 0`.

Argument (R1 MT1; R2 a). The table echoes `a` and `b` as values, so the matched row has the same
codes, both bytes. Then `2^16 (anchor − E_j − s*) = 0` in the field, i.e. `anchor − E_j = s* ∈
[0, 35]`. `A_j`, `E_j`, `binade_j` are the row's values, a function of the key.

No-wraparound bound: all quantities below `2^23` (R2).

Checked: the table function equals the PIP's `A_j`, `T + 19` and binade on all 2,322,576 valid
`(a, b, s)` rows, full size (R1 `r1`; R2 `full_exhaustive.py 1`), including the vanish rule. The
committed table was checked on all 2,359,296 rows against the replay by the implementation, not
by a review. Scaled: R2 `g_a_lane.py`.

R3 read the committed folded layout (stored shifts 4–12, exact scaled slots 0–4, zero slots
13–35, shared exponent and binade columns, `b` recovered from the key) and reran `r1` through the
slot expressions: all 2,322,576 valid rows equal the PIP.

Residual: the lookup argument. The codes' binding to InputQuant is XR2. The `0x7F`/`0xFF` rows are
excluded only through MT2's `RC16(anchor − live)`.

## MT2 Lane liveness

Enforces: `live = 1` iff the lane has a live product, so that `X_L = anchor + 108·live` is the
PIP's `X_L` (`M_L + 127`, or 0 for an empty lane).

Columns: `live` (bit constraint), `anchor`; `(1 − live)·anchor = 0`; RC16(`anchor − live`).

Argument (R2 a; R1 MT2/MT3). `(1 − live)·anchor = 0` forces `live = 1` when `anchor ≠ 0`. With
`anchor = 0`, `live = 1` would need `RC16(−1)`, which fails, so `live = 0`.

No-wraparound bound: `anchor ∈ [0, 35]` by MT3, so `anchor − live ∈ [−1, 35]`.

Checked: full size, every `anchor ∈ [−2, 75]` × `live` with dependants repaired accepted exactly
the honest pair in 5,520 of 5,520 lanes (R1 `r5`). Scaled, `anchor` and `live` over the whole
field, 41,280,625 assignments, unique in all 625 exponent tuples; controls show each of the four
lane constraints is needed (R2 `g_a_lane.py`).

Residual: R2 notes that this RC16 "only has to exclude −1". Since the table change it also
excludes the `0x7F`/`0xFF` rows: matching one forces `anchor = 2^32 + s`, and `anchor − live` is
then not a 16-bit value. Narrowing or removing this range check has to re-check that argument.
The reviews predate this second role.

## MT3 Lane anchor (attainment)

Enforces: `anchor = max_j E_j`, i.e. `M_L + 19` for a live lane, 0 for an empty one.

Columns: `attainment[3]`; no lookup of its own. The `≥` side comes from MT1's key domain.

Argument (R2 a, shorter than R1's equivalent). The chain makes a product of eight field elements
zero, so `anchor = E_j*` for some `j*`, an integer in `[0, 35]`. Each `anchor − E_j` is then an
integer in `[−35, 35]` congruent to a slot in `[0, 35]`, hence non-negative. Attainment through a
zero product forces `anchor = 0`, which has no slot for a live product (R1).

No-wraparound bound: the chain products wrap, but are only tested for zero (R1, §12.3 claim 3).

Checked: as MT2 (R1 `r5`, "second-largest anchor" and "anchor ±1" in `r7`; R2: without the
chain, 431 of 625 scaled inputs are non-unique).

Residual: the lookup argument.

## MT4 Lane terms

Enforces: `U_L = floor((S_L·2^13 + 2^(n−1)) / 2^n)`, `n = min(X − X_L, 31)`, `U_L = S_L·2^13`
for `n = 0`: round to nearest, ties toward `+∞`.

Columns: `shift_power` (TENSIXSHIFT value at key `X − X_L ∈ [0, 255]`), `value_lo/hi`
(RC16, RC16(`2^3 value_hi`)), `remainder_lo/hi` and `remainder_bound_lo/hi` (RC16, RC16(`2^2 hi`)).
Identities `2x + P = 2P·Y + r'` and `r' + b + 1 = 2P`, `x = 2^13 S_L`.

Argument (R2 b; R1 MT4). By the limb fact, `Y`, `r'`, `b` are integers in the ranges above.
`r' + b + 1 = 2P` is an integer equation, so `0 ≤ r' ≤ 2P − 1`. The term identity then holds over
the integers and `Y = floor((2x + P)/(2P))`, the PIP's `U_L`; for `P = 1`, `r' = 1` and `Y = x`.
The cap 29 agrees with `min(n, 31)` because `|x| ≤ 28800·2^13 = 235,929,600 < 2^28`.

No-wraparound bound: `|2P·Y| < 2^58 + 2^46` (alias-tolerant; `2^58` for canonical limbs) and
`|2x + P − r'| < 2^31`, so the two sides differ by less than `2^59 < p`. The cap has zero margin:
cap 28 gives 5,637,091 mismatches, first at `S_L = −28800`, `d = 29`; `|S_L| = 28800` is reachable
(eight products `0x77 × 0x77`). Condition: `max |S_L| · 2^13 < 2^(cap − 1)` (R2 finding 1).

Checked: full-size function check over every `S_L ∈ [−28800, 28800]` × `d ∈ [0, 255]`,
14,745,856 pairs, 0 mismatches (R2 `full_exhaustive.py 2`). Over Goldilocks, 21,055,280 remainders
probed (all of them for `P ≤ 2^12`) admitted only the Euclidean floor (R1 `r6`); 23,871 limb
aliases accepted with identical outputs, every uncompensated one rejected (R1 `r4`). Scaled:
7,200 `(x, d)` inputs unique and correct, controls for cap, `Y` range and bound identity (R2
`g_bc_term.py`). No full-size solution-set enumeration (the remainder space is `2^30` per input);
the `2^59 < p` bound is by hand (R2).

Residual: the lookup argument; the committed TENSIXSHIFT. None of the value range checks can be
dropped: with one `Y` unranged, `lift` lets a prover reach an almost arbitrary significand (R1,
§12 claim 1).

## MT5 Accumulator term

Enforces: `W = floor((D + 2^(n_d−1)) / 2^(n_d))`, `n_d = min(X − de, 31)`, on the magnitude;
the sign is applied in MT7, so ties go away from zero.

Columns: as MT4 (`acc_term`) with key `X − de`, `x = D` and `2D + P_d = 2P_d·W + r'_d`; reads
`acc_in_*` (step 0) or step 0's `out_*` (step 1).

Argument (R2 c; R1 MT4/MT5). As MT4 with `0 ≤ D < 2^24`. For `n_d ≥ 25` the term is 0, so the cap
at 29 is harmless here.

No-wraparound bound: as MT4.

Checked: full-size function check over every `D ∈ {0} ∪ [2^23, 2^24)` × `d ∈ [0, 34] ∪ {255}`,
301,989,924 pairs, 0 mismatches (R2 `full_exhaustive.py 3`). Scaled: 1,056 inputs unique and
correct (R2).

Residual: `de = 0 ⇒ D = 0` and `acc_in_sign ∈ {0, 1}` are not constraints of this group; they
hold only through the accumulator invariant. In isolation the gadget accepts `(0, 0, D ≠ 0)` and
passes it through a step with no live lane (R2 c, `composite.log`).

## MT6 Common exponent

Enforces: `X = max(X_0, X_1, de)` for the step's two lanes.

Columns: `common_exponent`, no range check of its own; the three TENSIXSHIFT keys of MT4 and MT5;
`(X − X_a)(X − X_b)(X − de) = 0`.

Argument (R2 d; R1 MT6). The product puts `X` in `{X_a, X_b, de}`, all integers in `[0, 254]`
(MT2, invariant). A negative difference of two such integers is at least `p − 254` as a field
element and is outside the key domain `[0, 255]`, so `X` is at least each and equals one.

No-wraparound bound: differences in `[−254, 254]`.

Checked: full size, every `X ∈ [−2, 420]` on 2,760 steps accepted only the honest value (R1).
Scaled, `X` over the whole field, 199,175 assignments, unique (R2 `g_d_exp.py`).

Residual: `de ≤ 254` from the invariant; the lookup argument.

## MT7 Sum, sign, zero flag

Enforces: `V = U_a + U_b + W'`, `sgn = [V < 0]`, and `+0` for `V = 0`.

Columns: `sum_sign`, `sum_is_zero` (bits), `sum_abs` (no range check, none needed);
`sum_abs = (1 − 2 sign)(Y_a + Y_b + (1 − 2ds)W)`, `z·sum_abs = 0`, `z·sign = 0`.

Argument (R2 e; R1 MT7 gives the same through the wrong-sign residue). With `z = 0`, MT8's
identity `±V·lift = q·trunc + rem` holds over the integers and its right side is at least `2^23`,
so `V ≠ 0` and the sign is the sign of `V`. With `z = 1`, `sum_abs = 0` forces `V = 0`, and MT11
forces `(0,0,0)`.

No-wraparound bound: `|V| ≤ 2·235,929,600 + 2^24 − 1 = 488,636,415 < 2^29`; `|V|·lift < 2^52`
(R2; R1 states `< 2^53`), against a right side in `[2^23, 2^32)`, so the sides differ by less than
`2^53 < p`.

Checked: complete solution sets over Goldilocks for 60,000 signed `V` (powers of two, all-ones
patterns ±2, the maximum, random), each the single PIP output (R2 `g_e_fullsize.py`). Full-size
enumeration of `(sign, z, width ∈ [0, 34], ru, c)`: only `z = 1, sign = 0` in zero steps (R1
`r5`). 119 steps cancelling to zero from non-zero inputs were present in R1's traces.

Residual: `ds` is a bit only by the invariant.

## MT8 Width and normalisation

Enforces: `t = floor(log2 |V|)` as `width = t + 1`, and `q = floor(|V|·lift / trunc)` in
`[2^23, 2^24)` before rounding.

Columns: `sum_width`, `truncation_power`, `lifting_power` (WIDTH32, filter `1 − z`);
`normalized_lo/hi` (RC16 `q_lo`, RC16 `q_hi`, RC16(`2^9 (q_hi − 128)`) [1 − z]);
`normalized_remainder` (RC16 `rem`, RC16(`trunc − 1 − rem`) [1 − z]).

Argument (R1 MT8; R2 e). The unscaled and the shifted check together give `q_hi ∈ [128, 255]`,
so `q ∈ [2^23, 2^24)`; `rem ∈ [0, trunc)`. Then `|V|·lift ∈ [2^23·trunc, 2^24·trunc)`, which
holds for exactly one width in `[1, 32]`.

No-wraparound bound: as MT7. Reachable width `≤ 29`, so `trunc ≤ 2^5`; widths 30–32 are
unsatisfiable.

Checked: full-size function check for every magnitude in `[1, 2^29)`, 536,870,911 values, 0
mismatches (R2 `full_exhaustive.py 4`); the 60,000 complete solution sets of MT7. Scaled: 3,721
inputs unique and correct; without the unscaled `RC(q_hi)` two widths are accepted for some `V`
(upstream's "overshoot window") (R2 `g_e_sum.py`). Width ±1 and `q` ±1 rejected at every row
(R1 `r7`). Rounding the sandwich directly instead is unsound (R1, §12 claim 2).

Residual: the lookup argument; WIDTH32 is upstream's table, used inside its range.

## MT9 Final rounding

Enforces: the PIP's `f` before carry: round to nearest on the magnitude, ties away from zero;
no rounding for `t ≤ 23`.

Columns: `round_up` (bit, `z·ru = 0`), `round_slack` (RC16 [1 − z]);
`slack = (2ru − 1)(2 rem − trunc) + ru − 1`.

Argument (R1 MT9; R2 e). `ru = 1` needs `2 rem − trunc ≥ 0`, `ru = 0` needs
`trunc − 1 − 2 rem ≥ 0`; the wrong branch is a negative integer, outside RC16. A tie admits only
`ru = 1`. For width `≤ 24`, `trunc = 1`, `rem = 0`, `ru = 0`.

No-wraparound bound: `|2 rem − trunc| ≤ 2^9` (R2).

Checked: final ties toward zero (138 effective) and to even (38) rejected (R1 `r7`); scaled,
without the slack check 3,720 of 3,721 inputs non-unique (R2); full size through MT8's function
check.

Residual: rounding direction rests on this lookup only. `round_up` flipped with dependants
repaired passes a standalone proof and is stopped by RC16 on `round_slack`.

## MT10 Carry

Enforces: the PIP's `f = 2^24 ⇒ f = 2^23, R + 1`.

Columns: `round_carry` (bit, `z·c = 0`), `carry_slack_inverse`;
`c(q + ru − 2^24) = 0`, `(1 − c)((2^24 − q − ru)·inv − 1) = 0`.

Argument (R1 MT10; R2 E6). The two constraints give `c = [q + ru = 2^24]`.
`carry_slack_inverse` is free when `c = 1` and feeds nothing.

No-wraparound bound: `q + ru ≤ 2^24`.

Checked: 69 carries in R1's honest traces, `c` alternatives rejected (R1 `r5`, `r7`); 404 carries
in R2's targeted full-size port run; MT8's function check.

Residual: none beyond MT8.

## MT11 Output and the accumulator invariant

Enforces: `R = X + t − 23 (+ c)`, the stored significand, the sign, `+0` for `V = 0`, and
`R ≤ 254`.

Columns: `out_sign`, `out_exponent`, `out_significand`; RC16(`254 − out_exp`).

Argument (R1 MT11; R2 (I)–(III)). Base: first row and cell starts are `(0,0,0)`. A step with a
live lane has `X ≥ 109` and width `≥ 1`, so `R ≥ 86`; `R ≤ 254` by the guard; `out_sig ∈
[2^23, 2^24)`. A step without a live lane has zero lane terms, `X = de`, `P_d = 1`, `W = D`: the
output is the input. So `R ≤ 0` is unreachable and no lower guard is needed; `R ≥ 255` is
unreachable from any `de ≤ 254` (R2 (III)), so the guard never rejects an honest step.

No-wraparound bound: `254 − out_exp` is an RC16 key; reachable `R ≤ 160` (R1 F6). On the low
side the argument gives `R ≥ 86`, which suffices; the smallest `R` the randomized boundary
hunters reached is 109, also the minimum over 8,268,992 fuzzed cells.

Checked: full size, only the honest `(sign, z, width, ru, c)` in 2,570 of 2,570 non-zero steps
(R1 `r5`). Scaled composite of MT1–MT11, 9,785,389 steps: the AIR's output set is the single PIP
output; the PIP's `R ≤ 0` exit was reached 0 times (R2 `g_step_composite.py`).

Residual: the invariant is inductive (see "Facts").

## MT12 Accumulator chaining

Enforces: `CELL` starts from `+0`; step 1 reads step 0's output, step 0 reads the previous row's
step 1 output.

Columns: `acc_in_sign/exponent/significand`; `acc_in' = (1 − is_cell_final)·step1.out` on every
row (cyclic), `acc_in = 0` on the first row.

Argument (R1 MT12). The cyclic constraint copies or resets; row 0 is anchored to 0. R1: the last
row is cell-final by the schedule (MS3 with row 0's `cell_step = 0`), so the wrap resets. R2
reads the same constraints and lists "whether the schedule always makes the last row cell-final"
as not checked.

No-wraparound bound: none needed (copies).

Checked: `acc_in ± 1` rejected in 35,751 of 35,751 trials (R1). R3: the last row is cell-final
in every satisfying trace, so the wrap instance only restates the first-row reset; accumulator
restarted from `+0` or taken from another cell at one row, all other rows valid: 19,163
forgeries, each rejected by this constraint alone (XR4).

Residual: none beyond XR1.

## MT13 Cell result encoding

Enforces: the cell's FP32 word `sgn<<31 | R<<23 | (f − 2^23)`, or `0` for `+0`.

Columns: `cell_result_f32_lo/hi` (RC16 each);
`is_cell_final·(lo + 2^16 hi − 2^31 sign − 2^23 out_exp − out_sig + 2^23(1 − z₁)) = 0`.

Argument (R1 MT13; R2 E8). By the invariant the right side is `0` or below `2^32`, so the two
16-bit limbs are its unique split. The limbs are free on non-final rows and not exported there.

No-wraparound bound: `< 2^32`.

Checked: cell words equal the PIP transcription on 1,144 cells (R1 `r2`); full-size port, 6,000
cells and 240,000 steps against the replay (R2 `port_fullsize.py`).

Residual: none in the table. The export under `is_cell_final·(1 − is_padding)` through the
cell-result CTL to XorFold is XR3.

## MT14 Census bounds (`E_CELL`, lane grids, `NZ`)

Enforces: `e_cell ≥ e(M_ij) + 139` constant over the cell, `grid_L ≥ E_GRID` of the lane
(`max(anchor + 128, E_CELL)` for a live lane, `E_CELL` for an empty one), and `NZ = 0` only in a
cell where nothing is skippable.

Columns: `e_cell`, `cell_nonzero`, `lanes[l].grid`. Lookups: BYTES2(`e_cell − binade_2i`,
`e_cell − binade_2i+1`); RC16(`grid_L − e_cell`); RC16(`grid_L − anchor_L − 128·live_L`);
RC16(`e_cell − out_exp − 12`) [1 − z]. Constraints `(1 − final)(e_cell' − e_cell) = 0`, `NZ` bit,
`(1 − NZ)·e_cell = 0`, `(1 − NZ)·grid_L = 0`.

Argument (R1 MT14–MT16; R2 f). The lookups give `e_cell ≥` every product binade and `≥ R + 12`
of every non-zero step, constant over the cell; `grid_L ≥ e_cell` and, for a live lane, `grid_L ≥
anchor_L + 128 = M_L − 10 + 157` with `anchor_L` exact (MT3). The upper side is free and only
adds skips. `NZ = 0` forces `e_cell = 0`, hence every binade 0 and every step zero.

No-wraparound bound: census keys below `2^24` (R1). Completeness: honest `e_cell ≤ 172` (R1 F6)
or `≤ 173` (R2 f), below the BYTES2 limit of `binade + 255`.

Checked: lowering `E_CELL`, a grid or `NZ` with grids, flags and count repaired: 0 of 92,170
accepted, full size (R1 `r8`). Scaled, `e_cell` and grid over the whole field, 1.53e10
assignments: no understated flag accepted; controls without either grid lookup admit one (R2
`g_f_census.py`). Full size, 6,000 random cells: grids and flags equal an independent census from
the PIP text (R2); 1,392 lane grids equal `tensix_policy.py` (`DESIGN.md` §5).

R3: `E_CELL` split into two parts of one cell, each constant at its own maximum, all rows
valid: 6,017 forgeries, each rejected by the transition `(1 − final)(e_cell' − e_cell) = 0` alone.

Residual: the lookup argument; the census definition itself is a policy choice.

## MT15 Skip flags

Enforces: `skip_j = 0` only if the product is not skippable, `λ_a + λ_b ≥ 128·E_GRID + 45952`.

Columns: `skip_flag` (bit, `is_padding·skip = 0`, `(1 − NZ)·skip = 0`), `lambda_a/b` (from
InputQuant); RC16(`λ_a + λ_b − 128·grid_L − 45952`) [NZ·(1 − skip)].

Argument (R1 MT14–MT16; R2 f). A non-skip claim needs the certificate in `[0, 2^16)`; with no
wrap this implies the PIP's non-skip condition at `grid_L ≥ E_GRID`. `skip = 1` is always allowed
and only adds skips.

No-wraparound bound: `grid_L ≤ e_cell + 65535`, `e_cell ≤ 156 + 255`, so
`128·grid_L + 45952 < 2^24`. Each `λ` is a non-negative integer below `2^16` (at most 65,471) by
InputQuant's lookups alone, so the key has magnitude below `2^24` and cannot wrap (R3 §7). With
`λ ≤ 54,207` (`LAMBDA_MAX`) the honest maximum certificate is `2·54207 − 128·121 − 45952 =
46,974 < 2^16`; the boundary hunters reached exactly 46,974 at `λ = LAMBDA_MAX`.

Checked: as MT14 (R1 `r8`: every true skip flag lowered; R2 scaled).

Residual: `λ ≤ 54,207` is a derived bound, not a constraint (R3 F4); soundness does not need it.
If `λ` could exceed it, a non-skip key above `2^16` could not be certified and the prover would
have to count the product as skipped, which works against the prover. `cell_skips` forged to zero
passes a standalone proof and is stopped by this lookup.

## MT16 Skip count

Enforces: `cell_skips` = number of skipped summands of the cell, exported to XorFold.

Columns: `cell_skips`; anchor, reset at cell starts, accumulate (as B200 MB16).

Argument (R1 MT14–MT16; R2 f). A running sum of bits, reset at cell starts, so it equals the
sum of the flags. Every dishonest freedom upstream of it (larger `e_cell`, larger grid,
`skip = 1`, `NZ = 1` in a zero cell) raises the count; XorFold uses it only in the budget gate,
where a larger count can only make the proof fail.

No-wraparound bound: at most `k/32 · 32` bits per cell.

Checked: lowered running count rejected (R1 `r8`). R3: count restarted at one row, all rows
valid: 10,000 forgeries, each rejected by this transition alone; flags cleared at one row and the
count restored at another, in the targeted multi-row set (XR4).

Residual: none in the table; the channel and XorFold's budget gate are XR3.

## XR1 Schedule and boundaries

Enforces: `is_cell_final`, `is_padding`, `cell_step`, the cell coordinates and the operand bases
are functions of the row index; a live cell has exactly `k/32` rows in step order; the last row is
cell-final; phantom (padding) rows carry nothing into a channel or into the next cell.

Columns: the eleven schedule columns (MS1–MS14, B200's function); the cyclic constraints of MT12,
MT14 and MT16; MT1's `is_padding · E_j = 0`, MT15's `is_padding · skip = 0`.

Argument (R3 §1). On a live row MS4 and MS5 give `is_cell_final = [cell_step = k/32 − 1]`, a bit
without a boolean constraint; on a phantom row MS6 forces 1. MS1 and MS3 make `cell_step` count
0, 1, … and reset after a final row, so it reaches `k/32 − 1` after exactly `k/32` rows. MS9 and
MS10 make `is_padding` the indicator of cell position `≥ h·w`. The trace height is fixed by the
verifier (degree bits are checked, and are public inputs of the wrapper), so the live part is
exactly `h·w` cells. The wrap of MS3 reads `0 = (cell_step_last + 1)(1 − final_last)`, which forces
the last row to be final; the four cyclic Tensix constraints then only restate the first-row
resets. No Tensix lookup reads the next row, so there is no wrap instance of a lookup. On a
phantom row every `E_j`, anchor, `live`, step output, cell word, skip flag and count is 0, and its
`final = 1` cuts the accumulator, `E_CELL` and the count before the next row. Phantom rows are
outside both channel filters; their unfiltered lookups hit existing table rows.

No-wraparound bound: `cell_step` counts below the trace height, far below `p`.

Checked (R3): last row final in 23 of 23 honest traces (6 padded), `final_last = 0` rejected 23 of
23 (`s1`, `s3`); 5,631 schedule-carrying permutations (swaps, rotations, reversals, repeated rows,
steps or whole cells exchanged between cells, with accumulator, word, census and count recomputed
in the new order; 3,071 would export a different tuple), each passing every lookup and the
per-row operand check and rejected by the schedule constraints evaluated alone (`s2`); 2,400 cell
splits and merges and 2,160 phantom-row edits, only free columns accepted (`s3`).

Residual: on phantom rows the operand codes among zero-product pairs, both `λ` arrays, `e_cell`,
the grids and `cell_nonzero` are free (R3 F5); none reaches a channel. The schedule tests run on
traces with `k ≤ 1024`; the largest tile (`2^22` rows) was not run.

## XR2 Operand binding

Enforces: product position `t = 32j + i` of cell `(r, c)` holds the codes of `A'[r][t]` and
`B'[c][t]` and their `λ`, with the lane `floor(i/8)` and step `floor(i/16)` given by column
position.

Columns: 16 pair instances per side, tuple `(BASE + 32·CELL_STEP + 2i, c_2i + 2^8 c_2i+1, λ_2i,
λ_2i+1)`, filter `1 − is_padding` (B200's expression over the Tensix column map); looked side
InputQuant, unchanged from upstream, multiplicity `w` (A) or `h` (B) on even rows of live
elements.

Argument (R3 §2). By XR1 the key of instance `i` on row `j` of cell `(r, c)` is the integer
`r·k + 32j + 2i` (A) or `h·k + c·k + 32j + 2i` (B). On the looked side each key occurs on exactly
one row and the A and B key ranges are disjoint; with fewer than `p` terms the logUp identity
forces each of the `w` (or `h`) looking tuples to equal the looked one. The packed code is
injective because both bytes are TENSIXALIGN values on the Matmul side and DOWNSCALEREWRITE
outputs on the InputQuant side. A pair never straddles a lane. So no permutation is admitted
inside a row, across lanes, across steps or across rows; exchanging equal codes with different
`λ` is rejected as well, which matters because `λ` feeds the lane's certificate. On B200 the key
was finer than needed (one aligned group of 32); on Tensix it is exactly as fine as needed.

No-wraparound bound: keys below `h·k + w·k ≤ 2^22`; multiplicities below `p`.

Checked: products swapped between lanes, 69,174 of 69,174 effective trials rejected against the
operand mirror (R1). Honest multiplicities on 23 traces, none from phantom rows; `check_ctls`
balance on four Tensix fixtures including MoE (R3 `s1`). Proof level (R3, now a driver test):
products 0 and 8 of row 1 of cell 7 exchanged across lanes in a full Tensix batch, the cell
re-witnessed so that every AIR constraint and LUT lookup holds and XorFold follows the forger
(word `c84196c0` becomes `c8419700`); the prover produces a proof and the verifier rejects it at
cross-table lookup 2, the operand channel. The untouched control verifies.

Residual: starky's logUp argument; InputQuant's own row arithmetic for codes and `λ` (upstream).

## XR3 Result and census binding

Enforces: every live cell is exported exactly once, from its final row, with MT13's word and
MT16's count; XorFold folds exactly these and checks the skip budget over exactly the tile's
cells.

Columns: looked `(W·out_row + out_col, cell_result_f32_lo, cell_result_f32_hi, cell_skips)`,
filter `is_cell_final · (1 − is_padding)`; looking XorFold `(cell_id, lo, hi, cell_skips)`,
filter `1 − is_pad`, both verifier-recomputed.

Argument (R3 §3). The filter is pinned by XR1, so a non-final row cannot export. XorFold's looking
multiset has each index `0..h·w−1` once and both filters are bits, so the multisets are equal: no
cell twice, none omitted. `E_CELL` and the lane grids never leave the table; `cell_skips` rides
the result tuple and is the sum of all flags of the cell (MT16). XorFold sums the counts and
requires `skip_limit − running_skips` to be a 32-bit value on the last row, with `skip_limit =
floor(k·h·w/20)` recomputed by the verifier. Over-counting is free, under-counting is not.

No-wraparound bound: total count at most `h·w·k ≤ 2^27`.

Checked: honest traces export `h·w` tuples with keys `0..h·w−1` (R3 `s1`); a split `E_CELL` and a
restarted count are XR4's transition forgeries.

Residual: XorFold's row arithmetic (upstream, read only where the channel needs it).

## XR4 Multi-row cheats

Enforces: no combination of cheats at several rows of one cell yields a wrong word or a lower
count.

Argument (R3 §5). A constraint that reads one row is checked on that row whatever the others
hold, so in-row cheats cannot repair each other. What crosses rows is the schedule (XR1) and the
three chains: accumulator (MT12), `E_CELL` (MT14), skip count (MT16). Hence three searches:
transition-only forgeries against the chains, schedule-carrying forgeries against XR1, and
repaired random and targeted cheats at two and three rows.

Checked (R3, traces with `k ≥ 128`):

| Forgery | Effective | Rejected | Accepted with a wrong word or lower count |
| --- | ---: | ---: | ---: |
| accumulator restarted from `+0` at one row (`t2`) | 9,581 | 9,581, by MT12 alone | 0 |
| accumulator taken from another cell (`t2`) | 9,582 | 9,582, by MT12 alone | 0 |
| `E_CELL` split into two constant parts (`t2`) | 6,017 | 6,017, by MT14 alone | 0 |
| skip count restarted at one row (`t2`) | 10,000 | 10,000, by MT16 alone | 0 |
| random cheats at two rows, dependants repaired (`m1`) | 150,000 | 149,324 (458 no-op) | 0 |
| random cheats at three rows (`m1`) | 150,000 | 149,955 (24 no-op) | 0 |
| 18 targeted compensations across rows (`m1`) | 108,000 | 107,631 (369 no-op) | 0 |

The 239 accepted random witnesses export the honest word and no fewer skips, and differ from the
honest trace only in R1's free columns.

Residual: which single constraint rejects is established for the schedule and the one-frame
forgeries, for the rest only that some constraint rejects. Mostly a re-confirmation of row
locality; the decisive evidence is the transition and schedule searches with XR1's argument.

## Review coverage

| Review | Test | Domain | What | Result |
| --- | --- | --- | --- | --- |
| R1 | `r1` | full size | TENSIXALIGN mirror vs PIP, 2,322,576 rows; TENSIXSHIFT 256 rows; `step_bits` vs PIP, 2,000,000 random steps; 48 step and 58 cell vectors | equal |
| R1 | `r2` | full size | 23 honest traces, 1,144 cells, 5,422 steps: accepted, column-equal, words and census equal the PIP | equal |
| R1 | `r3` | full size | 1,583,063 single-column mutations on 565 rows | only free columns accepted |
| R1 | `r4` | full size | 3,000,000 random trials, 50 cheat kinds, dependants repaired | 0 wrong outputs |
| R1 | `r5` | full size | all `(anchor, live)`, all `X`, all `(sign, z, width, ru, c)` on 1,380 rows: 3,574,200 candidates | only honest accepted |
| R1 | `r6` | full size | 21,055,280 term remainders over the field | only the Euclidean floor |
| R1 | `r7` | full size | 439,182 targeted alternatives (rounding modes, ties, width, `q`, `X`, anchor, `A_j`) | 0 accepted |
| R1 | `r8` | full size | 92,170 census-lowering trials | 0 accepted |
| R1 | `r9` | full size | `0x7F`/`0xFF` operands | accepted at `a4544d5a`; table changed since (MT1, MT2) |
| R2 | `g_a_lane.py` | scaled, exhaustive | lane anchor and liveness, 41,280,625 assignments, with controls | unique, correct |
| R2 | `g_bc_term.py` | scaled, exhaustive | lane and accumulator terms, 7,200 + 1,056 inputs, two fields, with controls | unique, correct |
| R2 | `g_d_exp.py` | scaled, exhaustive | common exponent, 199,175 assignments | unique, correct |
| R2 | `g_e_sum.py` | scaled, exhaustive | sum through rounding and carry, 3,721 inputs, about 1.46e9 assignments each | unique, correct |
| R2 | `g_e_fullsize.py` | full size, sampled | complete solution sets over Goldilocks for 60,000 `V` | single PIP output |
| R2 | `g_f_census.py` | scaled, exhaustive | census, 28,900 inputs, 1.53e10 assignments, with controls | no understatement |
| R2 | `g_step_composite.py` | scaled | MT1–MT11 chained, 9,785,389 steps | single PIP output |
| R2 | `full_exhaustive.py 1–4` | full size, exhaustive function checks | 2,322,576 table rows; 14,745,856 lane-term pairs; 301,989,924 accumulator-term pairs; 536,870,911 magnitudes | 0 mismatches |
| R2 | `port_fullsize.py` | full size, sampled | 171,637 rows, every in-row constraint and 154 lookups, against the replay | 0 violations |
| R3 | `s1` | full size | 23 honest traces: last row final, exports, operand multiplicities, phantom-row lookups | as stated |
| R3 | `s2` | full size | 5,631 schedule-carrying permutations | 0 accepted, all rejected by the schedule |
| R3 | `s3` | full size | 2,400 cell splits and merges, 2,160 phantom-row edits, boundary frames | only free columns accepted |
| R3 | `t2` | full size | 35,180 transition-only forgeries | each rejected by exactly one frame |
| R3 | `m1` | full size | 300,000 random and 108,000 targeted multi-row cheats, `k ≥ 128` | 0 wrong; 239 accepted, free columns only |
| R3 | `q4` | full size | lookup registration for the three devices | nothing dropped; Tensix 637 instances, Matmul 154 |
| R3 | `n1` | full size | native replay against the AIR model and a PIP transcription | 72,200 cells and 1,024 rank-32 outputs equal |
| R3 | driver forgery | proof level | two products exchanged across lanes, every row valid | rejected at the operand channel; control verifies |
| R4 | cache rebuild | integration | two-device verifier cache from the branch against upstream's | byte-identical, 2,624,474 bytes |
| R4 | budget test | integration | Tensix recursion circuit size | stage 1 130,091 gates (limit 131,072), stage 2 7,537 |
| R4 | `pip_model.py` | full size, sampled | plaintext port against a model written from the PIP text alone: 55,440 cells (`k` = 32, 64, 96), 200,000 steps, 4,560 NaN-code inputs | 0 mismatches |

R3's findings were a missing multi-row test suite, a channel assembly that could silently drop a
lookup whose table has no channel, a Scale value read through the B200 policy, the derived status
of `λ ≤ 54,207`, free columns on phantom rows and the missing pinned setup; none needed a
constraint change. The first three are fixed on the branch (tests ported, an assertion that no
lookup is dropped, the device's own policy). R4's findings F1–F6 (share-facing plain verification
of device 4 ungated, the recursion budget checked only in an ignored test, no fail-closed test
through the embedded cache and the Go node, the threshold-table coupling asserted only in a test,
doc comments that contradicted the code, test-only code in production modules) are fixed on the
branch, and the consensus pins above were added.

## Randomized tests

Default-off large runs on the branch, after the reviews:

| Test | Size | Result |
| --- | --- | --- |
| tile fuzz, eleven operand families | 20,350 tiles, 8,268,992 cells | plaintext replay = reference replay = AIR on every cell word and census; every constraint holds and every lookup is served by the committed tables (multiset balance checked on a leading sub-batch) |
| boundary hunters (constructions and hill-climbs) | 25,000,035 cells | extremes reached exactly: lane sum `S_L` 28,800 and sum `V` 488,636,415 in magnitude, width 29, `E_CELL` 172, certificate key 46,974 at `λ = LAMBDA_MAX`; smallest `R` 109 |
| statement level against the Python port | 330 statements | verdict and rejection reason equal |
| accepted jobs proved | 12 jobs | proof verifies; proven jackpot digest = plaintext digest |
| relabelled proofs | 300 (device byte switched between Tensix and H100 or B200) | all rejected |

## Not reviewed

- starky's lookup and cross-table argument, the batch FRI and the recursive wrapper circuits
  (upstream); R4 checked only the wrapper's size and the device public input.
- The unchanged upstream tables, and the row arithmetic of InputQuant, XorFold and Scale
  (upstream; read only where a channel needed it).
- That `λ ≤ 54,207` follows from a constraint (R3 F4); soundness does not depend on it (MT15).
- The largest tile (`2^22` rows): no review or test ran it; the largest trace in the multi-row
  search has `k = 1024`.
- MoE (expert-parallel) jobs in the statement-level differential against the Python port.
