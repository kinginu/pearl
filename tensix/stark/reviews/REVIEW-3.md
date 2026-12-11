# REVIEW-3: the Tensix matmul STARK across rows and across tables

Reviewed: a local worktree of the reference implementation, branch `tensix/integ` at `999ad7ac` (exported to
`/tmp/tensix-review3/tree`; the later `d62e805b` changes only formatting in `circuit/ctl.rs`,
`driver.rs`, `matmul_tensix/{forgery,mod}.rs`). Paths below are relative to `zk-pow/src/v4/`.
Specification `tensix/pip-9999.md`, design `tensix/stark/DESIGN.md`, plan `/tmp/tensix-integ/PLAN.md`.
Scope: the "Not checked" list of REVIEW-1 and the "Not decided" list of REVIEW-2. The per-row
gadgets are taken as sound. Field: Goldilocks. Date: 2026-12-08. All source trees were read only.

## Verdict

No accepted wrong witness and no soundness break was found in the schedule, the two main
channels, the registered lookups, the phantom rows or the verifier side. Every multi-row forgery
I built was rejected, and for the forgeries that keep every row valid on its own I could show
which single constraint rejects them. The findings are hardening and test gaps (F1 to F6); none
needs a constraint change.

What this verdict rests on that I did not re-derive: starky's logUp argument and the batch FRI
(upstream), InputQuant's and XorFold's own row arithmetic (upstream, unchanged for Tensix), and
the two earlier reviews for everything inside one row.

## Findings, by severity

### F1 (low; test gap) — nothing in the tree tests the multi-row and cross-table surface of the Tensix AIR

- Location: `circuit/matmul_tensix/{tests,review_tests,prove_tests}.rs`, `circuit/driver.rs:1614`
  (`tensix_lookup_bound_forgeries_are_rejected`).
- Gap: the tamper tests change one row (plus cell-wide census values). The proof-level forgeries
  are both LUT-bound (rejected by channel 9, RANGE16). No test moves rows, breaks one transition
  with valid rows on both sides, touches a phantom row, or exercises the operand channel with a
  forged trace. The schedule tests exist only against the B200 AIR
  (`matmul_b200_stark/stark.rs:1396-1500`). MT12, MT14, MT16 and both channel filters are Tensix
  code.
- Evidence that the constraints hold (this review, section 5): 5,631 row permutations, 2,400 cell
  splits and merges, 35,180 transition-only forgeries, 300,000 random and 108,000 targeted
  multi-row cheats, one proof-level operand swap: none accepted.
- Fix: port the `review3` module (appended to
  `/tmp/tensix-review3/review_tests_with_review3.rs`, tests `s1`, `s2`, `s3`, `t2`, `m1`, `q4`,
  `n1`), `forge_product_swap` (`/tmp/tensix-review3/forgery_with_review3.rs`) and the driver test
  (`/tmp/tensix-review3/driver_review3.diff`). Runtime: 9 s for the quick set, 17 s for the full
  `m1`, 70 s for the driver test (release, 3 threads).

### F2 (low; hardening, upstream pattern) — the CTL assembly drops a lookup whose table has no channel

- Location: `circuit/ctl.rs:263-287` (`lut_cross_table_lookups`).
- Gap: the looking side of each LUT channel is built by `lookups.iter().filter(|l| l.table == table)`
  over the device's table list. An inventory entry that targets a table outside that list is
  placed in no channel and constrains nothing; the only assertion is the converse (every table has
  a consumer, `:280`). The Tensix list (`luts/tensix.rs:127-149`) leaves out six tables that other
  devices commit (`ProdAlign15`, `WidthNorm`, `Pow2G`, `B200Align`, `Pow2Gb`,
  `DownscaleThreshold`), so the risk is real for a future edit of any Tensix-batch inventory.
- State today: nothing is dropped. For Tensix all 637 inventory instances (Matmul 154) target a
  committed table; H100 602, B200 595 likewise (test `q4`). An honest prover would also notice,
  because `LutMultiplicities::table_position` panics on an uncommitted table
  (`luts/witness.rs:43-48`); a verifier would not.
- Fix: in `lut_cross_table_lookups`, assert that the number of looking instances over all channels
  equals the total inventory length. Regression test: `q4_no_lookup_is_dropped_by_the_ctl_assembly`.

### F3 (low; latent device default) — `ScaleProgram::dead_limit` reads the B200 policy for every device

- Location: `circuit/scale_stark/stark.rs:423` (`JackpotPolicy::default()`, which is
  `for_device(Device::B200)`, `api/jackpot_policy.rs:74-78`).
- Effect today: none. `for_device` returns the same `tau_idle`, `eps_idle`, `rms_min_a/b` for all
  three devices (`jackpot_policy.rs:82-90`), and the const assertion at `scale_stark/stark.rs:370-382`
  covers `rms_min` for Tensix. It is the one place I found where a statement with device byte 4
  runs through a B200-labelled value on the verifier side (the `DEAD_LIMIT` public inputs).
- Fix: `JackpotPolicy::for_device(self.device)`; extend the const assertion to `eps_idle` and
  `tau_idle` if they must stay device-independent.

### F4 (informational; documentation) — `lambda <= 54207` is a derived bound, not a check

- Location: `circuit/unpredictability.rs:173-178` (`LAMBDA_MAX`), cited by
  `matmul_b200_stark/stark.rs:988`, `matmul_h100/stark.rs:1502` and REVIEW-2.
- What I found: no constraint and no table caps `lambda` or the encodings at 436. InputQuant V11
  (`input_quant_stark/stark.rs:1968-1987`, at `999ad7ac`) sets `lambda = live * (128*max(X_ENC, SIGMA_ENC) - 2624
  + LOG_FRACTION)`, `X_ENC = (1 - X_IS_ZERO)(ALPHA_EXP + E*(X) - 1) + X_WIDTH` (`:1878-1888`),
  with `ALPHA_EXP` range-checked to `[1, 254]` (`input_quant_stark/ctl.rs:361-362`), the width from
  WIDTH16 and the fraction from LOG16. From these lookups alone I can derive `lambda < 2^16`
  (at most 65,471); the documented 54,207 needs the in-scheme argument "the largest `alpha*x`",
  which I did not trace to a constraint. Not confirmed either way.
- Consequence for Tensix: none for soundness (section 7). For completeness a prover that cannot
  certify a non-skip sets the flag, which only raises its own count.
- Fix: reword the comments ("honest/in-scheme bound") or point them at the constraint that gives 436.

### F5 (informational) — free columns on phantom rows

On a phantom row a prover may choose: operand codes among zero-product pairs, both `lambda`
arrays (any field element, as long as an enabled certificate lookup is served), `e_cell` in
`[0, 255]`, the four grids, `cell_nonzero`. Accepted in 480 of 480 trials (`s3`). None reaches a
channel: the operand filter is `1 - is_padding`, the result filter `is_cell_final*(1 - is_padding)`,
and `cell_skips`, the skip flags, the accumulator and the cell word are pinned to 0 there
(section 1). On non-final live rows the cell word is free (800 of 800), as REVIEW-1 F5 said.

### F6 (informational; open integration item) — a Tensix proof has no pinned verifier setup yet

`Device::ALL` is `[H100, B200]` (`api/public_params.rs:163`); `build_cache`, `contains_all_devices`
(`circuit/circuit_utils.rs:150`) and the embedded cache follow it. `Fp8VerifierCache::verify_share`
fails closed for a Tensix statement (`api/zk.rs:387-391`, test
`tensix_derives_a_stark_statement_and_rejects_without_a_cached_setup`). So the committed contents
of TENSIXALIGN and TENSIXSHIFT are not yet a consensus constant: every Tensix verification in the
tree uses a cap computed from the code under test. See "To re-check after integration".

## 1. Schedule and boundaries

Constraints: MT0 calls the shared `eval_matmul_schedule_constraints`
(`matmul_tensix/stark.rs:599`; body `matmul_b200_stark/stark.rs:604-726`, MS1 to MS14) on the
eleven schedule columns. It is B200's code, not a copy, with the same public inputs
`[k/32, w, h*w, h*k]`. Tensix adds no schedule column (H100's window columns are not needed: a
lane's grid is bound inside its row).

**What the schedule pins.** Write `F`, `P`, `S` for `is_cell_final`, `is_padding`, `cell_step`.

- `F` is a function of the row. On a live row MS4 (`:645-647`) gives `F*(S - (rpc-1)) = 0` and MS5
  (`:648-651`) gives `F = 1` or `S != rpc-1`; so `F = [S = rpc-1]`, a bit, without a boolean
  constraint. On a phantom row MS6 (`:654-655`) gives `F = 1`.
- `S` is the row's index in its cell: MS1 anchors 0, MS3 (`:634-637`, cyclic) gives
  `S' = (S+1)(1-F)`. `S` counts 0, 1, ... and the trace is shorter than `p`, so it reaches `rpc-1`
  after exactly `rpc` rows. A live cell has exactly `k/32` rows, in step order.
- `(out_row, out_col)` is the canonical row-major walk (MS7, MS8, MS13, MS14), the bases are
  `out_row*k` and `h*k + out_col*k` (MS11, MS12).
- `P = [cell position >= h*w]`: MS1 anchors 0, MS9 (`:675-678`) lets it change only on entering
  position `h*w`, MS10 (`:679-683`) forces 1 there.
- The trace height is fixed by the verifier (`driver.rs:1001`, `proof.proof.degree_bits ==
  self.degree_bits`; in the wrapper the degree bits are public inputs, `wrapper.rs:539`), and it is
  at least `h*w*k/32`. So the live part is exactly `h*w` cells of `k/32` rows.

**The last row.** The wrap frame of MS3 reads `S_0 = (S_last + 1)(1 - F_last)` with `S_0 = 0`. `S_last
= p - 1` is impossible, so `F_last = 1` in every satisfying trace, padded or not. Honest traces:
23 of 23 (6 padded), test `s1`. Tampered (`F_last = 0`): rejected 23 of 23 (`s3`).

**What the wrap binds.** Four Tensix constraints are cyclic (`constraint`, not
`constraint_transition`): MT12 (`:758-759`), MT14 (`:782-783`), and the two halves of MT16
(`:810-815`). With `F_last = 1` their wrap instances read `acc_in(row 0) = 0` and
`cell_skips(row 0) = flag sum of row 0`, which the first-row constraints (`:762`, `:807`) state
anyway, and MT14's is vacuous. The wrap adds no fact beyond "the last row is cell-final". No
Tensix lookup reads the next row (B200's POW2GB carry lookup does; Tensix carries the accumulator
in three copy columns instead), so there is no wrap instance of a lookup.

**How the chains work.**

| Chain | Constraint | Reset | Exported |
| --- | --- | --- | --- |
| accumulator | `acc_in' = (1-F)*step1.out` for sign, exponent, significand (`:750-760`); step 1 reads step 0's `out_*` in the row | row 0 (`:761-763`); after every `F = 1` row | the word at `F = 1` rows (MT13, `:765-777`) |
| `E_CELL` | `(1-F)(e_cell' - e_cell) = 0` (`:781-783`) | free after `F = 1` | not exported |
| skip count | `F*(cell_skips' - flags') = 0`, `(1-F)(cell_skips' - cell_skips - flags') = 0` (`:804-815`) | row 0 (`:807`) | `cell_skips` at `F = 1` rows |

MT14 and MT16 are B200's MB13 and MB16 verbatim (`matmul_b200_stark/stark.rs:966-970`,
`:1001-1013`). The difference on Tensix is that the grid is a per-lane column: it needs no
transition of its own, because each lane's grid is bound in its row to the cell-constant `e_cell`
and to its own anchor (`matmul_tensix/ctl.rs:204-215`). MT12 replaces B200's next-row lookup and
needs the invariant "every accumulator is `(0,0,0)` or a normal triple", which the two reviews
proved by induction over exactly this chain.

**Fewer rows, more rows, reordered rows.** Not possible:

- Fewer or more rows in a cell needs `F` at another step: MS4/MS5. A cell closed at a middle row
  with the accumulator, census and count restarted after it (the forger's best repair), with the
  step counter restarting or running on: 1,600 trials, 0 accepted. The flag suppressed on a
  cell's last row: 800 trials, 0 accepted (`s3`).
- Reordering is the interesting case on this device, because a permutation of rows that carries
  `cell_step` (and with it the operand key) leaves the operand multiset unchanged: the operand
  channel cannot see it. The schedule can: `S` must count up. Test `s2`, on traces with `k >= 128`:
  swap, adjacent swap, rotation, reversal of the rows of a cell; one row repeated in place of
  another (669 trials; the only kind that changes the operand multiset); one step exchanged
  between two cells with coordinates and bases travelling along; two whole cells exchanged; each with the
  final flag travelling or staying in place; accumulator, word, census and count recomputed in
  the new physical order. 5,631 effective forgeries (3,071 of them would export a different
  tuple). In all of them the lookups and the per-row operand check pass and the shared schedule
  constraints alone reject (evaluated separately from the rest of the AIR).

**Phantom rows.** Count: `trace_padded_height(h*w*k/32) - h*w*k/32`, heights from
`{2^7, 2^10, 2^13, 2^16, ..., 2^22}` (`trace_padding.rs:6`); none for `16 x 16 x 1024`, 1,259,008 at
the largest tile. Each is its own one-row cell at position `h*w + t`. What the constraints force
on a phantom row:

| Value | Forced to | By |
| --- | --- | --- |
| `P`, `F`, `S` | 1, 1, 0 | MS9/MS10, MS6, MS3 |
| every `E_j` | 0, so every product is a zero product with `A_j = 0` | MT1 `is_padding*E_j = 0` (`:615-618`) + TENSIXALIGN |
| anchors, `live`, `X_L` | 0 | MT3 attainment, `RC16(anchor - live)` |
| `acc_in` | 0 | MT12 (the previous row is cell-final) |
| both step outputs, the cell word | 0 | `V = 0` forces `z = 1` (MT8 with `q >= 2^23`), MT11, MT13 (`F = 1`) |
| skip flags, `cell_skips` | 0 | MT15 `is_padding*skip = 0` (`:798`), MT16 reset |

A phantom row cannot inject a value: the row after it starts from `acc_in = 0` and a fresh count
(both gated by the phantom row's `F = 1`), and `e_cell` is cut at every `F = 1`. It is excluded
from both main channels by `1 - is_padding` (`matmul_tensix/ctl.rs:26`, `:63-69`). Its LUT lookups
are not filtered by padding; they hit rows that exist (TENSIXALIGN key of a zero product at slot
0, TENSIXSHIFT key 0, RANGE16 0 and 254, BYTES2 `(e_cell, e_cell)`; WIDTH32 is off because
`z = 1`). Checked on every phantom row of the six padded traces (`s1`). Tampering (`s3`, 240 trials
each): live claim, not cell-final, skip flag, skip count, incoming accumulator, live product,
non-zero cell word: 0 accepted. First phantom row inheriting the last cell's accumulator: 0 of
6. The free columns are F5.

## 2. Operand binding

Channel 2 (`circuit/ctl.rs:214`): looking `ctl_operand_codes_looking_matmul_tensix`
(`matmul_tensix/ctl.rs:22-50`), looked `ctl_operand_codes_looked_input_quant`
(`input_quant_stark/ctl.rs:139-171`). The looked side is unchanged from upstream; the looking side
is B200's expression over the Tensix column map.

| | Tuple | Filter |
| --- | --- | --- |
| Matmul, 16 instances per side, `i = 0..15` | `(BASE + 32*CELL_STEP + 2i, c_2i + 2^8 c_2i+1, lambda_2i, lambda_2i+1)` | `1 - is_padding` |
| InputQuant A | `(ELEM_IDX, code + 2^8 code', lambda, lambda')` (`'` = next row) | `w * IS_EVEN_ROW * a_live` |
| InputQuant B | `(ELEM_IDX + h*k, ...)` | `h * IS_EVEN_ROW * b_live` |

Argument. By section 1 the key of instance `i` on row `j` of cell `(r, c)` is the integer
`r*k + 32j + 2i` (A) or `h*k + c*k + 32j + 2i` (B). On the looked side `ELEM_IDX` is the row counter,
`IS_EVEN_ROW` alternates from 1, and `a_live = [ELEM_IDX < h*k]`, `b_live = [ELEM_IDX < w*k]`
(`input_quant_stark/stark.rs:2074-2135`, G6, G7, G12), so each key occurs on exactly one looked row
and the A and B key ranges `[0, h*k)` and `[h*k, h*k + w*k)` are disjoint. The filter value is the
multiplicity (`plonky2/starky/src/cross_table_lookup.rs:1256-1257`). Per key there are `w` (A) or
`h` (B) looking tuples and one looked tuple of that multiplicity; with fewer than `p` terms the
logUp identity forces every looking tuple to equal it. The packed code is injective because both
bytes are TENSIXALIGN values on the Matmul side (always-on lookup) and DOWNSCALEREWRITE outputs on
the InputQuant side. Hence:

- product position `t = 32j + i'` of cell `(r, c)` is bound to `A'[r][t]`, `B'[c][t]`, and to
  `lambda` of exactly those two elements (same tuple, same slot order);
- the lane and the step are column positions: pair `i` occupies columns `2i, 2i+1`, lane
  `floor(i'/8)` (`lane_of`), step `floor(i'/16)`; a pair never straddles a lane;
- no permutation is admitted: inside a row, across lanes, across steps or across rows of a cell.
  Swapping two positions with equal codes and equal `lambda` is the identity; with equal codes
  and different `lambda` it is rejected (the `lambda` slots differ), which matters because
  `lambda` feeds the lane's certificate.

Why the B200 argument carries over although position matters on Tensix: B200 sums one aligned
group of 32, so the position inside a row is irrelevant there and the key was finer than needed.
On Tensix the same key is exactly as fine as needed (lane = 8 consecutive positions, the pair
granularity is 2).

Checks. Multiplicities on honest traces: every A pair key `w` times, every B pair key `h` times,
none from phantom rows, 23 traces (`s1`); `check_ctls` balance on four Tensix fixtures
(`consistency.rs:912-935`, dense, asymmetric, `k = 2080`, MoE: pass). Proof level (new driver
test): in the `fixture_job` Tensix batch, products 0 and 8 of row 1 of cell 7 exchanged (codes
and `lambda` on both sides), the cell re-witnessed so that all AIR constraints and LUT lookups
hold, XorFold and the verifier's expectation following the forger: cell word `c84196c0` becomes
`c8419700`; the prover produces a proof; the verifier answers "Cross-table lookup 2 verification
failed". The untouched control verifies.

## 3. Result binding and the census

Channel 4 (`circuit/ctl.rs:219`): looked `ctl_cell_results_looked_matmul_tensix`
(`matmul_tensix/ctl.rs:53-71`), looking `ctl_cell_results_looking_xor_fold`
(`xor_fold_stark/ctl.rs:21-28`).

| | Tuple | Filter |
| --- | --- | --- |
| Matmul | `(W*out_row + out_col, cell_result_f32_lo, cell_result_f32_hi, cell_skips)` | `is_cell_final * (1 - is_padding)` |
| XorFold | `(cell_id, lo, hi, cell_skips)` | `1 - is_pad` |

- A non-final row cannot export: the filter is `F`, and `F` is pinned (section 1). Its word
  columns are free and unused.
- Each live cell is exported exactly once, under its row-major index. XorFold's `cell_id` and
  `is_pad` are verifier-recomputed columns (`xor_fold_stark/columns.rs:20-30, 78`), so the looking
  multiset has each index `0..h*w-1` once. Both filters are bits, so the multisets are equal: no
  cell twice, none omitted, and the word and count XorFold folds are the ones Matmul computed.
  Honest traces: `h*w` tuples with keys `0..h*w-1` (`s1`).
- The word at a final row is MT13's encoding of step 1's output (`:765-777`), both limbs RC16.
- Census: `E_CELL` and the lane grids never leave the Matmul table; there is no policy table.
  `cell_skips` rides the same tuple. At a final row it is the sum of all `32*k/32` flags of the
  cell (MT16), an integer in `[0, k]`.
- Budget: XorFold X4 (`xor_fold_stark/stark.rs:287-304`) sums `cell_skips` over all live rows and
  requires `skip_limit - running_skips` to be a 32-bit value on the last row; `skip_limit` is the
  public input `floor(k*h*w/20)`, recomputed by the verifier (`api/zk.rs:724`). The total is at most
  `h*w*k <= 2^27`, no wrap. So the budget is checked over exactly the tile's `h*w` cells. The rule
  and the constant are the PIP's ("the skip budget `k*h*w/20`").

The census direction is as the reviews found: over-counting is free, under-counting is not.
Across rows the only new question is whether a prover can use a different `E_CELL` in different
rows, or drop part of the count; section 5 (`t2`, T06 to T12) says no.

## 4. Lookup-borne facts under the committed tables

**Registration.** `lut_inventories` (`circuit/ctl.rs:237-251`) returns `matmul_tensix_lut_lookups()`
for Tensix, and `lut_cross_table_lookups` puts every instance on the looking side of its table's
channel. The inventory is the one the reviews analysed: `git diff a4544d5a 999ad7ac --
matmul_tensix/ctl.rs` renames `TensixLutLookup`/`TensixLut` to `LutLookup`/`LutTable` and changes
no key, value, coefficient or filter. Counts 32 TENSIXALIGN, 6 TENSIXSHIFT, 2 WIDTH32, 16 BYTES2,
98 RANGE16 = 154, and every instance has a channel (test `q4`; see F2).

**Filters.** 112 instances are unfiltered (`Filter::default()`, the constant 1): on every row,
phantom rows included. Filtered: the five per step under `1 - sum_is_zero` (WIDTH32,
`2^9(q_hi - 128)`, `trunc - 1 - rem`, `round_slack`, `e_cell - out_exp - 12`) and the 32 certificates
under `cell_nonzero*(1 - skip_i)`. All filter columns are constrained bits, so a prover cannot
weight a lookup. This is what the reviews assumed.

**The two new tables as committed.** A LUT AIR has no constraints; its fixed columns are bound by
the setup commitment and its multiplicity columns by the channel (`luts/stark.rs:454-457`).

| Risk listed in REVIEW-1 F2 | Committed table |
| --- | --- |
| folding cannot express rounding | 9 stored columns (`align_window = (4, 9)`, `luts/columns.rs:86`): slots 0 to 4 are `col1 * 2^(4-s)`, exact because `P = 16*qa*qb`; slots 5 to 12 are stored roundings; slots 13 to 35 the constant 0 (`luts/columns.rs:214-235`) |
| `E`, `binade` equal in every slot | shared columns (`luts/stark.rs:380-392`) |
| `a`, `b` in the value tuple | `a` stored, `b = (key - a)/256` (`luts/columns.rs:229-231`) |
| sign convention | field negative, also through the scaled slots (`luts/stark.rs:207-208`) |
| TENSIXSHIFT padding | 256 rows padded to `2^10` by repeating the last row (`luts/stark.rs:428-433`) |

All 2,322,576 valid `(a, b, shift)` rows read through the slot expressions equal an independent
transcription of the PIP (`r1`, rerun here), and the module's own exhaustive test passes.

**Codes `0x7F`/`0xFF`.** Their rows hold `E = 2^32` in every slot (`luts/tensix.rs:100-104`).
Binding one needs `anchor = 2^32 + s`, hence `live = 1` (MT2), and then `RC16(anchor - live)`
(`matmul_tensix/ctl.rs:121-126`, unfiltered) is not served. On a phantom row MT1 excludes it as
well. Checked by `r9` and `rejected_codes_have_unbindable_rows` (rerun). REVIEW-1 F1 is closed by
this. The native replay rejects the same codes (`api/utils.rs:714-720`).

**Multiplicities.** Largest count on one table row: 32 zero products on each of up to `2^22` rows,
`2^27`, far below `p`.

## 5. Multi-row cheats

Harness: the module's `review_tests.rs` (the port of REVIEW-1's harness: the real
`eval_packed_generic` on every frame including the wrap, the registered inventory against the
committed table columns, a native operand check), extended in a scratch copy so that the
dishonest generator takes overrides at several rows, an arbitrary placement of honest rows, and
a census that restarts after any row flagged final. Traces with `k >= 128` only (12 of the 23
contexts, `k` up to 1024).

Why most multi-row cheats are not new: a constraint that reads one row is checked on that row
whatever the other rows hold, so two in-row cheats cannot repair each other. What crosses rows
is the three chains of section 1 and the schedule. So the search has three parts.

**(a) Transition-only forgeries (`t2`).** Every row satisfies all in-row constraints, all its
lookups and its operand tuples; one chain value is inconsistent between rows `j-1` and `j`.

| Forgery | Effective | Rejected by frame `(j-1, j)` and by nothing else | Would change the export |
| --- | ---: | ---: | ---: |
| accumulator restarted from `+0` at row `j` (earlier rows dropped from the sum) | 9,581 | 9,581 | 9,428 |
| accumulator at row `j` taken from another cell | 9,582 | 9,582 | 9,506 |
| `E_CELL` constant on rows `< j` and on rows `>= j`, each part its own maximum | 6,017 | 6,017 | 2,385 |
| skip count restarted at row `j` | 10,000 | 10,000 | 10,000 |

So MT12, MT14 and MT16 are each the only thing between a prover and these forgeries, and each
holds.

**(b) Schedule-carrying forgeries (`s2`, `s3`)**: section 1. 5,631 permutations and 2,400 cell
splits or merges, 0 accepted, the schedule constraints rejecting each.

**(c) Repaired cheats at two and three rows (`m1`).** 150,000 trials with cheats at two rows and
150,000 at three rows of one cell (half adjacent rows, half random; one or two of the 50 cheat
kinds of REVIEW-1 per row; every dependent column of the row and all later rows repaired), and
18 targeted compensations, 6,000 trials each:

| | Tried | No-op | Rejected | Accepted |
| --- | ---: | ---: | ---: | ---: |
| random, two rows | 150,000 | 458 | 149,324 | 218 |
| random, three rows | 150,000 | 24 | 149,955 | 21 |
| T01 to T18 (out value changed at row `j` and undone in `acc_in` at `j+1`; lane term against the next row's accumulator term; `E_CELL` lowered on a run of rows or on all rows but one; skip count dipped and restored; flags cleared at one row and the count restored at another; `cell_nonzero = 0` on a run; grids lowered on two rows; zero flag, round-up, carry, width, anchor at row `j` against a compensation at `j+1`) | 108,000 | 369 | 107,631 | 0 |

In 140,812 of the two-row and 141,377 of the three-row random trials every cheated row differed
from the honest one. The 239 accepted witnesses export the honest word and no fewer skips, and
differ from the honest trace only in REVIEW-1's free columns (asserted per column). **Accepted
wrong witnesses: none.**

Limits: (c) mostly re-confirms row locality; the decisive evidence is (a) and (b) together with
the argument of section 1. The harness checks the operand channel row by row, which is the
channel's statement only when the schedule holds; that is why (b) evaluates the schedule
separately, and why I added one proof-level forgery (section 2).

## 6. The verifier side

**Public inputs of a Tensix proof** (`api/zk.rs:693-726`): Blake3 (keys, `HASH_A`, `HASH_B`, routing,
offsets, `HASH_JACKPOT`), InputQuant and Scale program inputs (both built with the statement's
device), Matmul `[k/32, w, h*w, h*k]`, XorFold `[floor(k*h*w/20)]`. All are recomputed from the
statement and compared for equality, with the per-table degree bits (`driver.rs:996-1006`). In the
wrapped form the vector also carries the statement digest, `zeta`, the known-column evaluations
and the compiled device as a circuit constant (`wrapper.rs:295-296`), compared with
`system.device()` (`wrapper.rs:607`): a Tensix statement checked against another device's circuit
fails on that slot. The Matmul table has no verifier-known columns
(`NUM_MATMUL_TENSIX_KNOWN_COLUMNS = 0`).

**Native recomputation.** The verifier recomputes the rank-32 noise products natively
(`api/zk.rs:575-584`, `device.matmul_fp8_parallel`, dispatch `api/utils.rs:39-43`) and feeds them to
InputQuant's known columns. For Tensix this is `api::utils::Tensix` (`api/utils.rs:727-922`), a port
of the vendor lane functions. It is **not** the AIR's model (`matmul_tensix/stark.rs` `step_witness`
with `luts/tensix.rs` `TensixProduct`): two independent implementations. I compared the native
one with the PIP line by line (multiplier inputs `2qa * 8qb = 16 qa qb`; `((2P >> s) + 1) >> 1`
equals the PIP's rounding and is 0 from shift 13; signed floor for the lane terms; magnitude then
sign for the accumulator; one rounding with carry; rank 32 is two steps from `+0`; NaN codes
rejected) and ran them against each other: 72,200 cells (60,000 at `k = 32`, the rest at 64, 128,
1024, twelve operand families) and 1,024 outputs of `matmul_fp8_parallel` at rank 32: native =
AIR model = transcription of the PIP, 0 mismatches (`n1`). The tree's own cross-checks
(`tensix_air_matches_the_plaintext_replay_and_census_*`) pass.

**Device-dependent code reached with device byte 4.** Every `match` on `Device` in non-test code
is exhaustive with an explicit Tensix arm; I found no `_ =>` arm that takes a device.

| Site | Tensix gets | Comment |
| --- | --- | --- |
| `api/public_params.rs:172-219` | `lg2_delta 0`, `fp8_window_bits 10`, `downscale_g (0.105, 0.105)` | the PIP's constants |
| `api/utils.rs:39-43` | `Tensix {}.matmul_fp8` | |
| `api/jackpot_policy.rs:291-297, 379-391` | lane window 8, grids from lane anchors | equals the AIR census (tests) |
| `circuit/ctl.rs:97-101, 122-128, 145-148, 206-210, 238-242` | Tensix arms | `lut_for_device` is `unreachable!()` for Tensix and not reached (`:146`) |
| `circuit/driver.rs:280-282, 966-968, 1028-1030`, `circuit/wrapper.rs:271-273` | Tensix arms | |
| `circuit/scale_stark/ctl.rs:538-544` | `DownscaleThresholdH100` | intended: rows depend on the device only through `lg2_delta` and `downscale_g`, equal to H100's |
| `circuit/scale_stark/stark.rs:423` | B200 policy via `default()` | F3; equal values today |
| `api/zk.rs:438-440` `sample_dense_statement()` | B200 | setup helper only |
| `Device::ALL` users (`bin/build_cache.rs:93`, `circuit_utils.rs:150`) | not included | F6, fails closed |
| `api/cpu_b.rs:53-63` | rejected | miner-side CPU preparation, not the verifier |

## 7. `lambda` and the certificate

Where the bound lives: F4. `lambda` is committed in InputQuant, defined by V11, and reaches Matmul
only through the operand tuple, bound to its position (section 2).

Soundness of the Tensix certificate `RC16(lambda_a + lambda_b - 128*grid_L - 45952)`
(`matmul_tensix/ctl.rs:226-243`) needs the key of a truly skippable product to stay out of
`[0, 2^16)`. On a live row both `lambda` are InputQuant's values, non-negative integers below
`2^16` by the lookups alone (F4), and `grid_L` is an integer in `[e_cell, e_cell + 65535]` with
`e_cell <= 255 + 156`. The key is an integer of magnitude below `2^24`: a negative one is at least
`p - 2^24` in the field. No wrap, with or without the 54,207 bound.

Domain for honest values: a non-zero cell has `grid_L >= e_cell >= 121` (the smallest product
binade), so the largest key is `2*54207 - 128*121 - 45952 = 46,974 < 2^16`; upstream's own
assertion uses 114 (`unpredictability.rs:545`). If `lambda` could exceed the documented bound, a
non-skip above `2^16` could not be certified and the prover would have to count it as skipped:
against the prover only.

## Upstream patterns, and whether they still hold

| Pattern | Copied from | Different on Tensix | Holds |
| --- | --- | --- | --- |
| schedule MS1 to MS14 | shared function | nothing | yes |
| operand channel, key `BASE + 32*S + 2i`, pair packing, multiplicity on the looked side | B200 | position inside the row matters | yes; the key already binds the pair position |
| cell-result channel | B200 | nothing | yes |
| `E_CELL` constancy, zero flag, skip flags, skip count | B200 MB13 to MB16 | grid per lane instead of per cell | yes; the lane grid is bound in-row |
| accumulator between rows | B200 uses a next-row lookup with a first-row flag | three copy columns, cyclic constraint, first-row zero | yes; simpler, no wrap instance |
| unbindable table rows | B200ALIGN serves NaN codes literally | TENSIXALIGN rows with `E = 2^32` | stricter than upstream |
| phantom rows | B200 (`is_padding*...`) | 32 zero products instead of a zero group | yes |

## Verified as sound

1. `F`, `P`, `S`, the coordinates and the bases are functions of the row index; the last row is
   cell-final; the wrap binds nothing else (section 1).
2. A live cell has exactly `k/32` rows in step order; rows cannot be dropped, added, repeated or
   reordered, inside a cell or across cells (sections 1 and 5).
3. Phantom rows export nothing, inject nothing and consume only existing table rows.
4. Every product position is bound to its two operand codes and their `lambda`, with the lane and
   step it belongs to (section 2), also at proof level.
5. Every live cell is exported once, from its final row, and the budget sums exactly the tile's
   cells (section 3).
6. The registered inventory is the reviewed one; nothing is dropped; the committed tables serve
   the row functions and no row for the rejected codes (section 4).
7. No multi-row forgery was accepted with a wrong word or a lower count (section 5).
8. The verifier's native replay equals the PIP and the AIR model on everything tested; no
   device-dependent verifier code silently uses another device's behaviour, except the equal-valued
   default of F3 (section 6).
9. The certificate cannot wrap (section 7).

## Not confirmed

- That `lambda <= 54207` follows from a constraint (F4).
- starky's lookup and cross-table argument, the batch FRI, the recursive wrapper circuits: taken
  from upstream. I ran the Tensix proof tests, I did not review that code.
- InputQuant's and XorFold's row arithmetic, and Scale: upstream, read only where a channel needed it.
- `api/noise.rs`: that the noise factors never contain a NaN code I take from the saturating
  cast; not tested exhaustively. If one did, a Tensix job would fail to derive (reject), not
  verify wrongly.
- The largest tile (`2^22` rows) was not run; the largest trace in the search has `k = 1024`.
- Outside `zk-pow/src/v4/{api,circuit}`: the Go node (`node/zkpow`, `node/blockchain`), the Go
  bindings and the Python miner enumerate devices too (plan section 1.4); not read.
- Which single constraint rejects a forgery is established for the schedule (evaluated alone)
  and for the one-frame forgeries; for the rest only that some constraint rejects.

## To re-check after integration

1. **Tensix in `Device::ALL` and the pinned cache** (plan T12): the rebuilt `v4_cache.bin` digest
   in `api/embedded_cache.rs`, `contains_all_devices`, and that the Tensix setup's LUT cap is
   computed from `tensix_lut_tables()` in the order of `luts/tensix.rs:127-149`. Run the ignored
   `tensix_lut_precommitment_commits_all_tables_once` and `r1` against the tables the cache commits.
2. **H100 and B200 unchanged**: the two-device cache digest `1e5bcf193a93ca39f5959760205bbf4f`
   (plan section 0) after the merge; I did not rebuild it.
3. **Any change to an inventory or to `tensix_lut_tables()`**: rerun `q4` (F2).
4. **Wrapped proofs** (`wrapped_api_roundtrip_and_tamper_rejection`,
   `tensix_proof_rejects_under_another_device`, ignored, large machine): not run here.
5. **The head of `tensix/integ`** moved while I worked (`05d91825`, `999ad7ac`, `d62e805b`); the
   constraint and channel code is identical in the last two. Re-diff `matmul_tensix/{stark,ctl}.rs`,
   `circuit/ctl.rs` and `luts/` against `999ad7ac` before the final merge.

## Runs

Build: scratch export of `999ad7ac` with the three scratch-only additions, own target dir,
`nice -n 15`, 3 threads, release.

```sh
cd /tmp/tensix-review3/tree/zk-pow
B=/tmp/tensix-review3/target/release/deps/zk_pow-4ad875c5166c4439
RAYON_NUM_THREADS=3 nice -n 15 $B matmul_tensix::review_tests::review3 --nocapture --test-threads=1
RAYON_NUM_THREADS=3 nice -n 15 $B matmul_tensix::review_tests::review3::m1_multi_row_cheats_full --ignored --nocapture
RAYON_NUM_THREADS=3 nice -n 15 $B review3_tensix_operand_swap --nocapture
```

| Test | What | Result |
| --- | --- | --- |
| `s1` | 23 honest traces: last row final; exports; operand multiplicities; phantom-row lookups | as stated |
| `s2` | 5,631 schedule-carrying permutations | 0 accepted, all rejected by the schedule |
| `s3` | 2,400 cell splits and merges; 2,160 phantom-row edits; boundary frames | only F5's free columns accepted |
| `t2` | 35,180 transition-only forgeries | each rejected by exactly one frame |
| `m1` full | 300,000 random and 108,000 targeted multi-row cheats, `k >= 128` | 0 wrong; 239 accepted, free columns only |
| `q4` | lookup registration for the three devices | nothing dropped; Tensix 637 instances |
| `n1` | native replay vs AIR model vs transcription | 72,200 cells and 1,024 rank-32 outputs equal |
| driver, new | proof-level product swap | rejected by channel 2; control verifies |
| existing | `one_tensix_*_balances_every_ctl_channel` (4), `luts::tensix::tests` (9), `r1`, `r2`, `r9`, `tensix_air_matches_*` (2), `tensix_lookup_bound_forgeries_are_rejected`, `tensix_api_roundtrips_and_rejects_tampering`, `tensix_derives_a_stark_statement_and_rejects_without_a_cached_setup` | pass |

## Files

- This review: `/tmp/tensix-review3/REVIEW-3.md`
- Harness with the `review3` module: `/tmp/tensix-review3/review_tests_with_review3.rs`
  (in the tree: `circuit/matmul_tensix/review_tests.rs`); generator patch and test sources in
  `/tmp/tensix-review3/scripts/`
- `forge_product_swap`: `/tmp/tensix-review3/forgery_with_review3.rs`; driver test:
  `/tmp/tensix-review3/driver_review3.diff`
- Logs: `/tmp/tensix-review3/logs/` (`quick.log`, `m1_full.log`, `operand_forgery.log`, `e2e.log`)
- Scratch tree and build: `/tmp/tensix-review3/tree`, `/tmp/tensix-review3/target`
