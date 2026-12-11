# Tensix matmul AIR skeleton: gadget-level uniqueness review (review 2)

Subject: `zk-pow/src/v4/circuit/matmul_tensix/{columns,stark,ctl}.rs` in
a local worktree of the reference implementation, branch `tensix-device`, `a4544d5a`.
Specification: `tensix/pip-9999.md` (`MatMul_TENSIX`, "Jackpot policy census"); design `tensix/stark/DESIGN.md`;
reference `tensix/tensix_replay.py`. Field: Goldilocks, `p = 2^64 - 2^32 + 1`
(`plonky2/field/src/goldilocks_field.rs:247`). All source trees were read only.

Method: each gadget is treated as a small constraint system. For each one I (1) wrote the constraints and
range checks down from the code, (2) enumerated every satisfying assignment of a scaled-down copy over a small
prime field, (3) gave the integer (no wrap-around) argument for the real widths, (4) ported the real equations
to Python and ran honest witnesses against `tensix_replay.py`.

## Result

**No counterexample. Every gadget a to e determines its output uniquely and the output equals the
specification; the census (f) is pinned in the direction that matters and free only in the direction that
hurts the prover.** No fix is required for soundness. Findings are limited to slack, one tight constant,
two properties that hold only by induction over rows, and wording in comments and the design note (section
"Findings").

What this does not cover is listed under "Not decided".

## Scripts and logs (all in `/tmp/tensix-review2/`)

| Script | What | Log |
| --- | --- | --- |
| `g_a_lane.py` | gadget a, scaled, exhaustive | `g_a.log` |
| `g_bc_term.py` | gadgets b and c, scaled, exhaustive, with controls | `g_bc.log` |
| `g_d_exp.py` | gadget d, scaled, exhaustive | `g_d.log` |
| `g_e_sum.py` | gadget e, scaled, exhaustive, with controls | `g_e.log` |
| `g_e_fullsize.py` | gadget e, full size, complete solution sets for 60,000 `V` | `g_e_full.log` |
| `g_f_census.py` | gadget f, scaled, exhaustive, with controls (about 10 min) | `g_f.log` |
| `g_step_composite.py` | gadgets a to e chained as set-valued solvers, scaled | `composite.log` |
| `full_exhaustive.py` | full-size exhaustive function checks against the replay | `full123.log`, `full4.log` |
| `port_fullsize.py` | full-size port of witness, constraints, 154 lookups | `port_*.log` |

Interpreter: a local Python virtual environment (z3 is not installed there; everything is
brute force with numpy and plain Python). At most 3 processes at `nice -n 15`.

A "control" below is the same enumeration with one constraint removed or the field shrunk. Every control
produces non-unique or wrong outputs, which shows the enumeration can see a missing constraint.

How the enumerations treat linear identities: where an identity is linear in one witness with an invertible
coefficient (`Y` in the term identity, `q` in the normalisation identity) the script solves for that witness
in the field and then tests it against its range-check image. That is a complete enumeration of the solution
set, wrapped solutions included; the "assignments" counts in the logs are the sizes of the spaces covered.

## Common facts used below

- `RC16(c * hi)` with `c = 2^(16-w)` and no unscaled companion does **not** bound `hi` to `w` bits: `hi` may be
  any `k / c mod p`, `k < 2^16`. It does bound the recomposition, because `2^16 * hi = 2^w * k` is an
  integer. So `lo + 2^16 hi` is an integer in `[0, 2^16 + 2^w (2^16 - 1))`: for the 13-bit limb
  `[0, 2^29 + 57344)`, for the 14-bit limbs `[0, 2^30 + 49152)`. Upstream documents the same pattern
  (`matmul_b200_stark/ctl.rs:104-108`). The scaled models keep this aliasing (`common.py: limb_image`).
- Accumulator invariant (I): every accumulator triple `(ds, de, D)` an honest or dishonest trace can carry is
  either `(0, 0, 0)` or has `ds in {0,1}`, `de in [1, 254]`, `D in [2^23, 2^24)`. Proof by induction over
  steps: base `acc_in = 0` on the first row (stark.rs:833-835) and after a cell-final row (824-832);
  step: by gadget e, a step outputs `(0,0,0)` when `z = 1` (816-819), else `(sign bit, X + W - 24 + c, f)`
  with `f in [2^23, 2^24)`, exponent `<= 254` by `RC16(254 - out_exp)` (ctl.rs:223-226), and exponent `>= 1`
  by (II).
- (II) `R >= 1` whenever `V != 0`, for every input satisfying (I): with a live lane `X >= 109` and `W >= 1`, so
  `R >= 109 + 1 - 24 = 86`; with no live lane both lane terms are 0, `X = de`, `V = +-D`, `W = 24`, no rounding,
  `R = de >= 1`. So the PIP's `R <= 0` exit is unreachable and the missing lower-bound check on
  `out_exponent` (DESIGN 12.5) is not needed.
- (III) `R >= 255` is unreachable in one step from any accumulator with `de <= 254`: lanes have `X_L <= 143`, so
  if `X >= 172` both lane shifts are `>= 29`, the lane terms are 0, `X = de`, `V = +-D`, `R = de <= 254`;
  otherwise `R <= 171 + 29 - 24 + 1`. The guard `RC16(254 - out_exp)` therefore never rejects an honest step.

## a. Lane anchor, `live`, `X_L`, lane sum

Constraints (per lane `L`, products `j = 0..7`):

| # | Constraint | Where |
| --- | --- | --- |
| A1 | TENSIXALIGN(key `a_j + 2^8 b_j + 2^16 (anchor - E_j)`; values `A_j, E_j, a_j, b_j, binade_j`), slots `s in [0, 35]` | ctl.rs:138-158 |
| A2 | `live (live - 1) = 0` | stark.rs:699 |
| A3 | `(1 - live) anchor = 0` | stark.rs:700-702 |
| A4 | `RC16(anchor - live)` | ctl.rs:161-166 |
| A5 | `att0 = f0 f1 f2`, `att1 = att0 f3 f4`, `att2 = att1 f5 f6`, `att2 f7 = 0`, `f_j = anchor - E_j` | stark.rs:706-722 |
| A6 | `is_padding * E_j = 0` | stark.rs:690-693 |
| out | `X_L = anchor + 108 live` (654-657), `S_L = sum_j A_j` (725) | |

Argument (full size). The table echoes `a, b` as values, so the row matched has the same codes and therefore
`2^16 (anchor - E_j - s') = 0`, i.e. `anchor - E_j = s' in [0, 35]` in the field, with `E_j = E(a_j, b_j) in
{0} u [1, 35]`. A5 is a product of eight field elements equal to zero, so `anchor = E_j*` for some `j*`, an
integer in `[0, 35]`. Then each `anchor - E_j` is an integer in `[-35, 35]` congruent to a value in `[0, 35]`,
hence `>= 0`: `anchor = max_j E_j`. A3 forces `live = 1` when `anchor != 0`; A2 and A4 force `live = 0` when
`anchor = 0` (`-1` is not in RC16). `A_j` is then the table value at shift `anchor - E_j`. Nothing wraps: all
quantities are below `2^23`.

The table function `tensix_align_row` (stark.rs:184-193) agrees with the replay's operand decode and
alignment formula and with the PIP's `DECODE` on all 64,516 valid code pairs x 36 slots = 2,322,576 rows
(`full_exhaustive.py 1`, 0 mismatches); this includes the vanish rule (AIR: zero from shift 13; replay: zero
from shift 16; equal because `P < 2^12`).

Scaled enumeration (`g_a_lane.py`): lane width 8 -> 4 (one 3-factor link plus the closing factor), exponents
`[1,35]` -> `[1,4]`, slots `[0,4]`, RC16 -> `[0,32)`, offset 108 -> 8, `p = 257`; `anchor` and `live` range over
the whole field. 625 exponent tuples x 257^2 = 41,280,625 assignments: unique and correct in all 625.
390,625 full lanes (signs, three significands): `(X_L, S_L)` equals the scaled spec in all. Controls: without
A5, 431 inputs non-unique; without A4, without A3, without A2: 1, 624, 1 inputs non-unique. All four are
needed.

Required and implemented bounds: A4 only has to exclude `-1`; RC16 is wider than needed and harmless. No
missing bound.

## b. Lane term `U_L`

Constraints (per lane; `x = 2^13 S_L`, `d = X - X_L`):

| # | Constraint | Where |
| --- | --- | --- |
| T1 | TENSIXSHIFT(`d`; `P`), `d in [0, 255]`, `P = 2^min(d, 29)` | ctl.rs:170-182 |
| T2 | `2x + P = 2P Y + r`, `Y = v_lo + 2^16 v_hi - 2^28`, `r = r_lo + 2^16 r_hi` | stark.rs:638-647 |
| T3 | `r + b + 1 = 2P`, `b = b_lo + 2^16 b_hi` | stark.rs:648-650 |
| T4 | `RC16(v_lo)`, `RC16(2^3 v_hi)`, `RC16(r_lo)`, `RC16(2^2 r_hi)`, `RC16(b_lo)`, `RC16(2^2 b_hi)` | ctl.rs:111-125 |

Argument. By T4 and the aliasing fact, `Y + 2^28`, `r`, `b` are integers with `Y in [-2^28, 2^28 + 57344)`,
`r, b in [0, 2^30 + 49152)`. T3 is an integer equation (both sides below `2^32`), so `0 <= r <= 2P - 1`.
In T2, `|2x + P| < 2^30` (`|x| <= 28800 * 2^13 = 235,929,600`), `|2P Y| < 2^30 * (2^28 + 2^16)`, so the two
sides differ by less than `2^59 < p`: T2 holds over the integers and `Y = floor((2x + P) / 2P)`,
`r = (2x + P) mod 2P` are the only solution. `floor((2x + P)/2P) = floor((x + 2^(n-1)) / 2^n)` for `P = 2^n`,
`n >= 1`; for `n = 0`, `2x + 1 = 2Y + r` with `r in {0, 1}` gives `r = 1`, `Y = x`. Both are the PIP's `U_L`.

The cap. The PIP uses `n = min(d, 31)`, the table `min(d, 29)`. They agree exactly when
`floor((x + 2^28) / 2^29) = 0`, i.e. `-2^28 <= x < 2^28`, and for `n = 29, 30, 31` the PIP value is 0 under the
same condition. `|x| <= 235,929,600 < 2^28 = 268,435,456` for every lane (8 products, each `<= 3600`), valid
operands or the literal `0x7F`/`0xFF` rows alike. So **the cap is consistent; there is no counterexample**.
Checked at full size for every `S_L in [-28800, 28800]` and every `d in [0, 255]` (14,745,856 pairs,
`full_exhaustive.py 2`): 0 mismatches against the replay's `shift_round(S << 13, min(d, 31))`; largest `|Y|`
235,929,600, largest `r` 1,008,730,112 `< 2^30`.

The cap is **tight**: with `2^min(d, 28)` the same sweep gives 5,637,091 mismatches, first at
`S_L = -28800, d = 29` (AIR `-1`, PIP `0`). `|S_L| = 28800` is reachable (eight products `0x77 * 0x77`,
`q = 15`), and `d >= 29` is reachable inside a cell (accumulator exponents reach about 160, lanes start at 109).
A change of the lane width, the product range or the lift would need this constant re-derived:
the condition is `max |S_L| * 2^13 < 2^(cap - 1)`.

Scaled enumeration (`g_bc_term.py`): RC16 -> RC5; `Y` limbs 16+13 -> 5+3 (scale 4), `r`, `b` limbs 16+14 -> 5+4
(scale 2), cap 29 -> 8, PIP cap 31 -> 10, key domain -> `[0, 31]`, `|x| <= 112 = 0.875 * 2^7` (real
`0.879 * 2^28`), every integer `x`. Field: `p = 78,341`, the smallest prime above the no-wrap bound of T2
(78,319), and a roomy one. 7,200 `(x, d)` inputs, each against 528 `r` values x 280 `Y` values (limb images in
the field, aliases included): unique and equal to the scaled PIP in all 7,200, in both fields; also for every
`|x| < 2^7`. Controls: cap 7 gives 2,328 unique-but-wrong inputs (first `x = -112, d = 8`: `-1` against `0`);
no `Y` range check: all 7,200 non-unique; no T3: 1,800 non-unique; fields of 9,791 / 1,229 / 257: 5,915 /
6,641 / 7,200 non-unique.

Bounds: `Y` needs to be an integer with `|2P Y| < p - 2^31`; the implemented range `[-2^28, 2^28 + 57344)` is
sufficient and about 2^5 away from the field limit. `r` and `b` need only non-negativity and no wrap in T3.
All three have non-canonical limb splits (up to 8 for `Y`, up to 4 for `r`, `b`); the limbs are read by nothing
else (`term_value`, stark.rs:631-635), so this is witness malleability, not unsoundness. Nothing missing.

## c. Accumulator term `W`

Same T1 to T4 with `x = D`, `d = X - de` (stark.rs:743; ctl.rs:183-194), then `W' = (1 - 2 ds) W`
(stark.rs:758-760).

Argument. As in b with `0 <= D < 2^24`: `W = floor((D + 2^(n-1)) / 2^n)` on the magnitude, sign applied after,
which is the PIP's ties-away rule. Cap: for `n >= 25`, `D + 2^(n-1) < 2^n`, so the term is 0 for every
`d >= 25`, in particular for 29 to 31. Full size, every `D in {0} u [2^23, 2^24)` x `d in [0, 34] u {255}`
(301,989,924 pairs, `full_exhaustive.py 3`): 0 mismatches.

`de = 0`: the AIR never decodes a 32-bit word; it carries the triple, so "`D = 0` whatever the mantissa bits"
is invariant (I), not a constraint of this gadget. In isolation the gadget would accept `(0, 0, D != 0)` and,
with no live lane, pass it through (`composite.log`, last line: AIR `(0, 0, 200)`, PIP `+0`). With a live lane
it would not matter (`d >= 109`, `W = 0`). The invariant holds, so this is sound, but it depends on MT11's
zero path, MT12's reset and (II) together; a later edit to any of them should re-check it.
`ds` is boolean also only through (I): `acc_in_sign` has no bit constraint of its own.

`de = 255` cannot occur (invariant (I)); the PIP's treatment of an overflowed accumulator is unreachable by
(III).

Scaled enumeration: `D in {0} u [32, 64)`, 1,056 inputs, unique and correct in both fields.

## d. Common exponent `X`

| # | Constraint | Where |
| --- | --- | --- |
| D1, D2 | TENSIXSHIFT keys `X - anchor_L - 108 live_L in [0, 255]`, both lanes of the step | ctl.rs:170-182 |
| D3 | TENSIXSHIFT key `X - de in [0, 255]` | ctl.rs:183-191 |
| D4 | `(X - X_a)(X - X_b)(X - de) = 0` | stark.rs:746-753 |

Argument. D4 puts `X` in `{X_a, X_b, de}`, all integers in `[0, 254]` (gadget a, invariant (I)). A difference
of two such integers is in `[-254, 254]`; a negative one is `>= p - 254` as a field element and outside the key
domain. So `X >= ` all three and equals one: `X = max`. `X` needs no range check of its own.

Scaled (`g_d_exp.py`): exponents `[0, 30]`, key domain `[0, 31]`, `p = 257`, `X` over the whole field: 775
inputs x 257 = 199,175 assignments, unique and equal to the maximum in all. Controls: no D4: 775/775
non-unique; key domain close to the field size: 13 wrong.

## e. Sum, sign, normalisation, rounding, carry, packing

`V = Y_a + Y_b + (1 - 2 ds) W` is an integer with `|V| <= 2 * 235,929,600 + 16,777,215 = 488,636,415 < 2^29`.

| # | Constraint | Where |
| --- | --- | --- |
| E1 | `sum_abs = (1 - 2 sign) V`; `sign`, `z` bits; `z sum_abs = 0`; `z sign = 0` | stark.rs:756-771 |
| E2 | WIDTH32(`width`; `trunc`, `lift`) filtered by `1 - z`; `width in [1, 32]`, `trunc = 2^max(W-24,0)`, `lift = 2^max(24-W,0)` | ctl.rs:199-204 |
| E3 | `(1 - z)(sum_abs lift - q trunc - rem) = 0`, `q = q_lo + 2^16 q_hi` | stark.rs:774-777 |
| E4 | `RC16(q_lo)`, `RC16(q_hi)`, `RC16(2^9 (q_hi - 128))` [1-z], `RC16(rem)`, `RC16(trunc - 1 - rem)` [1-z] | ctl.rs:205-218 |
| E5 | `ru` bit; `z ru = 0`; `RC16(slack)` [1-z]; `(1 - z)(slack - ((2ru - 1)(2 rem - trunc) + ru - 1)) = 0` | stark.rs:780-790; ctl.rs:219-222 |
| E6 | `c` bit; `z c = 0`; `c (2^24 - q - ru) = 0`; `(1 - c)((2^24 - q - ru) inv - 1) = 0` | stark.rs:793-804 |
| E7 | `(1-z)(out_exp - (X + width - 24 + c)) = 0`; `(1-z)(out_sig - (q + ru - c 2^23)) = 0`; `(1-z)(out_sign - sign) = 0`; `z out_* = 0`; `RC16(254 - out_exp)` | stark.rs:807-819; ctl.rs:223-226 |
| E8 | at cell-final rows `lo + 2^16 hi = 2^31 out_sign + 2^23 out_exp + out_sig - 2^23 (1 - z)`; `RC16(lo)`, `RC16(hi)` | stark.rs:838-849; ctl.rs:230-231 |

Argument. `sum_abs` has no range check and does not need one. On a row with `z = 0`: E4 gives `q_hi in
[128, 255]` (the unscaled and the scaled check together), so `q in [2^23, 2^24)`, and `0 <= rem <= trunc - 1`.
E3 reads `+-V * lift = q trunc + rem (mod p)` with `|V| lift < 2^29 * 2^23 = 2^52` and the right side in
`[2^23, 2^32)`. The two sides differ by less than `2^53 < p`, so the equation holds over the integers; the
right side is positive, so the sign is the sign of `V` and `V != 0`; `q = floor(|V| lift / trunc)` in
`[2^23, 2^24)` holds for exactly one table row, `width = bitlength(|V|)`. On a row with `z = 1`, `sum_abs = 0`
forces `V = 0` and E7 forces the output to `(0, 0, 0)`. So `z = [V = 0]` and `sign = [V < 0]`.
E5: `|2 rem - trunc| <= 2^9`, so `slack >= 0` selects exactly `ru = [2 rem >= trunc]`; for `width <= 24`,
`trunc = 1`, `rem = 0`, `ru = 0`. E6: `c = [q + ru = 2^24]`. Then `out_sig = q + ru` or `2^23`, and
`out_exp = X + t - 23 + c` with `t = width - 1`: the PIP's `f` and `R`. `V = 0` gives `+0`.
E8: by (I) the right side is `0` or `sign << 31 | exp << 23 | (f - 2^23) < 2^32`, so the two RC16 limbs are
its unique split.

Full size: for every magnitude in `[1, 2^29)` (536,870,911 values, `full_exhaustive.py 4`) the unique
`(width, q, ru, c)` gives the replay's mantissa and exponent, 0 mismatches. Complete solution sets over
Goldilocks for 60,000 signed `V` (powers of two and all-ones patterns +-2, the maximum, random;
`g_e_fullsize.py`): each set is the single PIP output.

Scaled enumeration (`g_e_sum.py`): significand 24 -> 8 bits, RC16 -> RC5, `q` limbs 5+3 with
`RC5(2^3 (q_hi - 4))`, width table `[1, 12]`, `|V| <= 1860 = 0.91 * 2^11` (real `0.91 * 2^29`). Field
`p = 242,197`, the smallest prime above `|V|_max lift_max + q_max trunc_max + rem_max`, and a roomy one.
3,721 inputs, about 1.46e9 assignments covered each: unique and correct in all, in both fields; also for every
`|V| < 2^12` (8,191 inputs); beyond the table 402 inputs are unsatisfiable and none is wrong. Controls: without
the unscaled `RC(q_hi)` 430 inputs non-unique (e.g. `V = -1135`: widths 11 and 10 both accepted, the upstream
"overshoot window"); without `rem < trunc` 3,718; without the slack check 3,720; fields of 4,111 / 16,411:
3,690 / 192 non-unique.

Bounds: `q` exactly `[2^23, 2^24)` (needed exactly, both ends); `rem` exactly `[0, trunc)` (needed exactly);
`slack` 16 bits where 9 suffice (harmless); `width` table to 32 where 29 is the reachable maximum (harmless:
widths 30 to 32 are unsatisfiable); `out_exp <= 254` (needed for E8); lower bound of `out_exp` implied by (II);
`sum_abs` none (not needed); on `z = 1` rows `q`, `rem`, `width`, `trunc`, `lift`, `slack` are unconstrained
beyond RC16 and feed nothing.

Composite (`g_step_composite.py`): gadgets a to e chained through set-valued solvers in one scaled model
(8-bit significand, 2-product lanes, cap 10, `p = 2,197,487` just above the term bound): 47,089 lane pairs
from `+0`, every valid accumulator triple with exponent in `[1, 24]` x 1,500 lane pairs, and every step-1
output x 600 lane pairs, 9,785,389 steps: the AIR's output set is the single scaled-PIP output in all; the
PIP's `R <= 0` exit was reached 0 times.

## f. Census

| # | Constraint | Where |
| --- | --- | --- |
| F1 | `(1 - final)(e_cell' - e_cell) = 0` | stark.rs:853-855 |
| F2 | `nz` bit; `(1 - nz) e_cell = 0`; `(1 - nz) grid_L = 0` | stark.rs:856-864 |
| F3 | BYTES2(`e_cell - binade_2i`, `e_cell - binade_2i+1`) | ctl.rs:235-245 |
| F4 | `RC16(grid_L - e_cell)` | ctl.rs:248-251 |
| F5 | `RC16(grid_L - anchor_L - 128 live_L)` | ctl.rs:252-256 |
| F6 | `RC16(e_cell - out_exp - 12)` filtered by `1 - z` | ctl.rs:258-266 |
| F7 | `skip_i` bit; `is_padding skip_i = 0`; `(1 - nz) skip_i = 0` | stark.rs:868-874 |
| F8 | `RC16(lam_a + lam_b - 128 grid_L - 45952)` filtered by `nz (1 - skip_i)` | ctl.rs:269-285 |
| F9 | `cell_skips` is the running sum of the flags inside the cell | stark.rs:877-887 |

Direction of each quantity:

| Quantity | Pinned | Free | Effect of the free direction |
| --- | --- | --- | --- |
| `binade_j`, `anchor_L`, `live_L` | exact (TENSIXALIGN values, gadget a) | – | – |
| `e_cell` | `>= max(product binades of the cell, R + 12 of every nonzero step)`; `0` iff allowed to be | up to `min_j binade_j + 255` of each row (F3) | raises every grid: more skips |
| `nz` | `1` on every row of a nonzero cell (`e_cell >= 121`) | on a jointly zero cell either value | `nz = 1` only adds certificate obligations |
| `grid_L` | `>= max(e_cell, anchor_L + 128 live_L)` | up to `+65535` | higher threshold: more skips |
| `skip_i` | `0` only with a certificate `lam_a + lam_b >= 128 grid_L + 45952`, hence only if truly not skippable | `1` always allowed when `nz = 1` | more skips |
| `cell_skips` | exact sum of the flags | – | – |

So the count exported to XorFold is a lower-bounded quantity: `cell_skips >= ` the specified count, with
equality available to the honest prover. XorFold uses it only in the budget gate
(`xor_fold_stark/stark.rs:302-304`, `skip_limit - running_skips - slack = 0`, slack range-checked), where a
larger count can only make the proof fail. **The unpinned direction does not favour a cheating prover.**

No wrap in F8: `grid_L <= e_cell + 65535` and `e_cell <= 156 + 255`, so `128 grid_L + 45952 < 2^24`; with
`lam <= 54,207` each (`unpredictability.rs:178`, `LAMBDA_MAX`) the key of a truly skippable product is a
negative integer of magnitude `< 2^24`, far outside RC16. Completeness of F8: the largest honest key is
`2 * 54,207 - 128 * 121 - 45,952 = 46,974 < 2^16`. Completeness of F3: honest `e_cell <= 173`
(`|acc| < 2^34` for `k <= 65536`), below 255.

Zero cells: `nz = 0` forces `e_cell = 0`, hence all binades 0 on every row of the cell and every step zero
(F6), so it is available only for jointly zero cells, where the PIP counts nothing; with `nz = 0` all flags
are 0. In a nonzero cell an empty lane has `live = 0` and F5 is vacuous, so `grid_L >= e_cell`, which is the
PIP's rule for an omitted lane branch. Offsets: `M_L - 10 + 157 = anchor + 128` and `e(M) - 18 + 157 =
e(M) + 139 = e_cell` (stark.rs:61-66).

Scaled enumeration (`g_f_census.py`): one-row cell, one lane of two products, one step output; `p = 257`;
BYTES2 -> `[0, 16)`, RC16 -> `[0, 32)`; `e_cell` and `grid` over the whole field, `nz` and the flags over bits.
28,900 inputs, 1.53e10 assignments: a flag below the specified one is accepted in 0 inputs; the specified
assignment is accepted in all; `nz = 1` with a grid below the specified one in 0; overstatement possible in
13,228. Controls: without F4, 712 inputs admit an understated flag; without F5, 13,591; with `p = 67` (the F8
key wraps) 26,408.

Full size: 6,000 random cells (`k` from 32 to 256, 21,637 rows) through the port with the census columns:
the honest census satisfies F2 to F8, and its grids and flags equal a census computed independently from the
PIP text with floating-point magnitudes (`port_fullsize.py cells`, 0 failures).

## Full-size port (`port_fullsize.py`)

Witness generation, every in-row constraint MT1 to MT11, MT13 to MT15 and all 154 lookups (table membership
against the row functions) over Goldilocks, checked on each row; step outputs compared with
`tensix_replay.mvmul_step`.

| Run | Rows | Steps compared | Replay mismatches | Constraint / lookup violations |
| --- | ---: | ---: | ---: | ---: |
| random, seeds 11, 12, 13 | 120,000 | 240,000 | 0 | 0 / 0 |
| targeted, seed 21 | 30,000 | 60,000 | 0 | 0 / 0 |
| cells with census, seed 31 | 21,637 | 6,000 cells | 0 | 0 / 0 |

The random runs never hit the rounding carry and stop at width 27; the targeted run adds all-equal extreme
products and near-all-ones accumulators and reaches 404 carries, width 29, `|Y| = 235,929,600` and
`r = 1,008,730,112`. Random accumulators include `+0`, exponent field 0 with mantissa bits, and exponents over
`[1, 254]`; no row left the AIR's domain (consistent with (III)).

## Findings

None of these is a soundness defect.

1. **Cap 29 is exactly tight** (gadget b). Correct for `|S_L| <= 28800`; cap 28 is already wrong. The comment
   at stark.rs:57 states the bound; it does not say that the bound has no margin in the cap. Worth a
   compile-time assertion tying `SHIFT_CAP` to `8 * 3600 * 2^LANE_TERM_LIFT < 2^(SHIFT_CAP - 1)`.
2. **Two properties hold only by induction across rows**, not inside their gadget: `de = 0 => D = 0` and
   `ds in {0, 1}` (gadget c). Both follow from (I). They are worth stating in the module documentation,
   because a local reading of MT5 and MT7 does not show them.
3. **High limbs are not canonical** (gadgets b, c). `RC16(2^3 v_hi)` and `RC16(2^2 r_hi)` bound the
   recomposed values, not the limbs. The comment at ctl.rs:109 ("`Y + 2^28 < 2^29`, `r' < 2^30`") is
   slightly stronger than what is enforced (`< 2^29 + 57344`, `< 2^30 + 49152`). Sound as analysed; if
   canonical limbs are wanted, an unscaled `RC16` per high limb does it (18 lookups per row), which I do not
   recommend.
4. **`sum_abs` is not range-checked** and DESIGN section 2 lists it as "`< 2^30`". The bound that holds is
   `< 2^29` and it is a consequence of E3 and E4, not a check. Same table: `normalized_remainder` and
   `round_slack` are listed as `< 2^6`; reachable values are `< 2^5` and the table would allow `2^8`.
5. **`e_cell` has an upper bound nobody needs** (`<= min binade of the row + 255`, from using BYTES2 where B200
   uses RC16). It is harmless for soundness and for completeness (honest maximum about 173).
6. **Lower bound on `out_exponent`** (DESIGN 12.5): not needed, by (II). The extra `RC16(out_exp - 1)` the
   design offers would be redundant.

Wider than needed (slack) or absent, per column:

| Column | Implemented | Needed for uniqueness | Verdict |
| --- | --- | --- | --- |
| `anchor` | `RC16(anchor - live)`, exact via A1 + A5 | exclude `anchor - live = -1` | wider, harmless |
| `live` | bit, A3, A4 | same | exact |
| `attainment[3]` | defined by A5 | – | exact |
| `aligned_products`, `product_exponents`, `product_binades`, codes | TENSIXALIGN values | – | exact |
| `shift_power` | TENSIXSHIFT value | – | exact |
| `value_lo/hi` (`Y`) | `[-2^28, 2^28 + 57344)`, limbs not canonical | integer, `|2P Y| < p - 2^31` | sufficient; limb slack harmless |
| `remainder_*`, `remainder_bound_*` | `[0, 2^30 + 49152)`, limbs not canonical | `>= 0`, no wrap in T3 | sufficient; limb slack harmless |
| `common_exponent` | none | none (D4 + key domains) | absent, not needed |
| `sum_sign`, `sum_is_zero`, `round_up`, `round_carry` | bits | bits | exact |
| `sum_abs` | none | none (E3 + E4) | absent, not needed |
| `sum_width`, `truncation_power`, `lifting_power` | WIDTH32 `[1, 32]` on `z = 0` | `[1, 29]` | wider, harmless |
| `normalized_lo/hi` | `[2^23, 2^24)` on `z = 0` | exactly that | exact |
| `normalized_remainder` | `[0, trunc)` on `z = 0` | exactly that | exact |
| `round_slack` | 16 bits on `z = 0` | `>= 0`, 9 bits | wider, harmless |
| `carry_slack_inverse` | E6 | – | free when `c = 1`, feeds nothing |
| `out_exponent` | `<= 254` | `[1, 254]` on nonzero | lower bound implied by (II) |
| `out_sign`, `out_significand` | E7 | – | exact |
| `acc_in_*` | MT12 copies | (I) | exact by induction |
| `cell_result_f32_lo/hi` | RC16 each | 16 bits each | exact at cell-final rows |
| `e_cell` | `[max binade, min binade + 255]`, `>= R + 12` | lower bound | upper bound unneeded |
| `grid` | `>= e_cell`, `>= anchor + 128 live`, 16-bit slack above | lower bound | upper side free, prover-unfavourable |
| `cell_nonzero` | bit, F2 | – | free only on zero cells |
| `skip_flag` | bit, F7, certificate for 0 | certificate for 0 | 1 is free, prover-unfavourable |
| `cell_skips` | F9 | – | exact |
| `lambda_a/b` | operand CTL (not in this AIR) | `< 2^16`-scale integers | assumed, see below |

## Not decided

- **The two new tables are stubs.** TENSIXALIGN and TENSIXSHIFT exist only as row functions
  (`tensix_align_row`, `tensix_shift_power`) and as the test mirror (`tests.rs:542-580`). Gadget a's argument
  needs the committed table to echo both codes as values and to have exactly slots 0 to 35; the planned folded
  layout (height `2^16`, 36 multiplicity columns) was not available to check. All statements about lookups
  are about the row functions.
- **CTL wiring**: filters, multiplicities and balance of the 154 lookups and of the operand and cell-result
  channels were not exercised (no prover run exists). The filter semantics were read from
  `plonky2/starky/src/lookup.rs:47-54` (default filter is the constant 1).
- **`lambda` range.** F8's no-wrap argument takes `lam <= 54,207` from the constant at `unpredictability.rs:178`
  (`LAMBDA_MAX`); I did not verify that InputQuant enforces it. On padding rows the lambdas are free field
  elements, which is harmless (flags are forced to 0 there).
- **Schedule and row wrap.** `is_cell_final`, `is_padding` and the shared schedule (MT0) were taken as
  correct. MT12, MT14 and MT16 are emitted with `constraint`, not `constraint_transition`, so they also bind
  the last row to the first; whether the schedule always makes the last row cell-final was not checked.
- **`0x7F` / `0xFF`.** The table function serves them (literal decode); the PIP rejects them. This AIR does
  not enforce the rejection (DESIGN 12.4 relies on the quantiser). The gadget arguments hold for them too
  (`P <= 3600`).
- **Scaled models are not proofs.** They keep the structure by my choice of scaling (stated per gadget), and
  their job is to catch a mistake in the algebra; the full-size claims rest on the integer arguments above,
  the full-size exhaustive function checks (which test the unique solution against the replay, not
  uniqueness), and the full-size solution-set enumeration for gadget e only. For gadgets b and c no full-size
  solution-set enumeration was run (the remainder space is `2^30` per input); the bound `2^59 < p` is by hand.
- I did not run the Rust tests or build the crate.
