# Machine-checked soundness of the Tensix matmul AIR

This directory holds a Lean 4 development that proves, for the `MatMul_TENSIX` table of the V4
verifier, that every trace satisfying the table's constraints, its lookups and its operand
channel exports, for each cell it exports, the FP32 word the specification's `CELL` computes from
the committed operands, and a skip count at least the specification's census count of that
cell. The constraint polynomials, the lookup inventory and the two channel halves are not
transcribed by hand: they are extracted from the Rust code and the Lean definitions are
generated from that extraction.

Status: `TensixFormal.matmul_tensix_sound` (`lean/TensixFormal/Final.lean`) is proved, with no
`sorry`, no added axiom and no `native_decide`; it depends on `propext`, `Classical.choice` and
`Quot.sound` only. Its hypotheses are shown satisfiable, in the kernel, on a small honest trace
(`NonVacuity.lean`). Nothing here has been reviewed by a human.

## Contents

T = trusted statement (a reader has to check it against the PIP and the Rust code),
P = proof (checked by the kernel; need not be read), G = generated, X = test or tool.

| Path | | What |
| --- | --- | --- |
| `extracted/tensix_air.json` | G | The AIR as dumped by the Rust test module: 243 constraints with row kinds, 154 lookups, 32 + 1 channel halves, 375 column names, 4 public-input names, committed rows of the small tables, TENSIXALIGN hash. |
| `extracted/tensix_air_points.json` | G | 64 random points with the Rust values of every constraint, lookup and channel expression. |
| `extracted/tensix_trace_small.json` | G | An honest trace from the Rust witness generator (`h = w = 2`, `k = 64`, 128 rows, 8 live). |
| `tools/gen_lean.py`, `tools/gen_trace.py` | X | Generators: dump to `Generated.lean`, trace to `TraceSmall.lean`. |
| `tools/check.sh` | X | Re-derives and re-checks everything on the Lean side (below). |
| `results/check.txt`, `results/rust-tests.txt` | | Output of `tools/check.sh` and of the Rust tests. |
| `lean/lakefile.toml`, `lean-toolchain`, `lake-manifest.json` | | Pin Lean, Mathlib and its dependencies. |
| `lean/TensixFormal.lean` | | Root module; imports every module, so `lake build` checks all of them. |
| `lean/TensixFormal/Generated.lean` | G | Every constraint, lookup and channel half; dispatchers `Air.constraint i`, `Air.lookup i`, `Air.kind i`, `Air.operandLooking i`, `Air.cellResultLooked`; column indices `Air.Col.*`; small-table rows; the dump's sha256. |
| `lean/TensixFormal/TraceSmall.lean` | G | The small honest trace as data. |
| `lean/TensixFormal/Field.lean` | T | `Fp = ZMod (2^64 − 2^32 + 1)`; primality of the modulus (P); no-wrap lemmas (P). |
| `lean/TensixFormal/Model.lean` | T | `Row F := ℕ → F` (used by the statement); column structures and positions used by the gadget theorems. |
| `lean/TensixFormal/Spec.lean` | T | `pip-9999.md` in Lean: `DECODE`, lanes, `STEP`, `CELL`, the census. |
| `lean/TensixFormal/Lookups.lean` | T | Meaning of a lookup (`Holds`, `InTable`) and the table row functions; tie theorems for TENSIXSHIFT, WIDTH32 (P). |
| `lean/TensixFormal/Trace.lean` | T | `Trace`, `KindAppliesAt`, `SatisfiesConstraints`, `SatisfiesLookups`; cell bookkeeping `stepIdx`, `cellIdx` and lemmas about them (P). |
| `lean/TensixFormal/Channels.lean` | T | Meaning of the operand channel and of an export. |
| `lean/TensixFormal/Final.lean` | T + P | Statement of `matmul_tensix_sound` (T); its proof and `census_sound` (P). |
| `lean/TensixFormal/SpecTests.lean` | X | 150 kernel evaluations of `Spec.lean` on the PIP's vectors. |
| `lean/TensixFormal/Layout.lean` | P | Structured column indices equal the extracted ones. |
| `lean/TensixFormal/AlignTable.lean` | P | The TENSIXALIGN row function computes the specification's `DECODE`, product, alignment, binade. |
| `lean/TensixFormal/ScheduleCore.lean`, `Schedule.lean` | P | MT0, the schedule: `schedule_sound`. |
| `lean/TensixFormal/Rep.lean` | P | Vocabulary: how columns represent accumulator words and lanes (`AccRep`, `LaneRep`, `LaneCensusRep`). |
| `lean/TensixFormal/LanesCore.lean`, `Lanes.lean` | P | MT1 to MT3: `lane_sound`. |
| `lean/TensixFormal/MT4Core.lean`, `MT4.lean` | P | MT4 lane term: `mt4_lane_term`, `mt4_lane_term_unique`. |
| `lean/TensixFormal/MT5.lean` | P | MT5 accumulator term: `mt5_acc_term`. |
| `lean/TensixFormal/MT8Core.lean`, `MT8.lean` | P | MT8 to MT10: `mt8to10_final_rounding`. |
| `lean/TensixFormal/StepCore.lean`, `Step.lean` | P | MT6, MT7, MT11 and composition of one step: `step_sound`. |
| `lean/TensixFormal/RowSound.lean` | P | Operand channel and schedule: `operand_binding`. |
| `lean/TensixFormal/CellSound.lean` | P | MT12 and the accumulator invariant over a cell: `cell_invariant`. |
| `lean/TensixFormal/Main.lean` | P | MT13 and the value half: `cell_word`, `matmul_tensix_value_sound`. |
| `lean/TensixFormal/CensusRow.lean`, `CensusCell.lean` | P | MT14 to MT16: `census_row`, `census_cell_row`, `not_skippable`. |
| `lean/TensixFormal/Witness.lean` | X | One concrete row satisfies the hypotheses of the MT4 and MT8 gadget theorems. |
| `lean/TensixFormal/TraceSmallFast.lean` | X | The small trace as a `Trace`, a search-tree copy proved equal to it, Boolean checkers for lookups and the operand channel. |
| `lean/TensixFormal/NonVacuity.lean` | X | The hypotheses of `matmul_tensix_sound` hold on the small honest trace (kernel-checked). |
| `lean/TensixFormal/Audit.lean` | X | `#print axioms` for the main results. |
| `lean/Check.lean` | X | Generated definitions vs Rust values at the points; constraints and channels on the small trace. |
| `lean/CheckAlign.lean` | X | Prints the Lean TENSIXALIGN row function over its whole domain. |

The Rust side is a test-only module on this branch (`tensix-pip`): the commits `c06cfff1`,
`87e53856` and `84edd3c6` on top of `eb33a7b7` (the tip of `tensix-device`) add
`zk-pow/src/v4/circuit/matmul_tensix/formal_extract.rs` (1,304 lines) and the checked-in dump
`zk-pow/src/v4/circuit/matmul_tensix/formal_extract/tensix_air.json`. The checked-in dump is
byte-identical to `extracted/tensix_air.json` (sha256 `0ae96b63…a04da3`). The point file and the small trace are not checked in; the tests write them when
`TENSIX_FORMAL_OUT` is set. No other tracked file changes except one `mod` line.
`results/rust-tests.txt` was recorded after the last edit of `formal_extract.rs`.

## Toolchain

| Component | Version |
| --- | --- |
| elan | 4.5.0 |
| Lean | 4.36.0 (`leanprover/lean4:v4.36.0`, commit `611c117b`) |
| Lake | 5.0.0-src+611c117 |
| Mathlib | tag `v4.36.0`, revision `fc4f59e577fe`; its dependencies as pinned in `lean/lake-manifest.json` |

Mathlib's prebuilt cache is fetched with `lake exe cache get`. Disk: 7.3 GB under
`lean/.lake/packages`, 0.3 GB of project build output, 3.1 GB for the toolchain.

## The theorem

Verbatim from `lean/TensixFormal/Final.lean`:

```lean
theorem matmul_tensix_sound (h w rpc : ℕ) (hrpc : 0 < rpc) (code lam : ℕ → ℕ)
    (hbytes : OperandCodesAreBytes code) (hlam : ∀ m, lam m < 65536) (t : Trace) (pi : Row Fp)
    (hpi0 : pi 0 = (rpc : Fp)) (hpi1 : pi 1 = (w : Fp)) (hpi2 : pi 2 = ((h * w : ℕ) : Fp))
    (hpi3 : pi 3 = ((h * (32 * rpc) : ℕ) : Fp))
    (hn : t.n ≤ glP) (hrpcP : rpc < glP) (hhw : h * w < glP)
    (hsize : h * (32 * rpc) + w * (32 * rpc) ≤ glP)
    (hC : t.SatisfiesConstraints pi) (hL : t.SatisfiesLookups pi)
    (hOp : ∀ r < t.n, OperandChannel h w (32 * rpc) code lam (t.row r) (t.row (t.next r)) pi) :
    ∀ r < t.n, Exports (t.row r) (t.row (t.next r)) pi →
      ∃ i j : ℕ, i < h ∧ j < w ∧ exportedKey (t.row r) (t.row (t.next r)) pi = ((i * w + j : ℕ) : Fp)
        ∧ (∃ word : ℕ, Spec.cell (32 * rpc) (fun u => code (i * (32 * rpc) + u))
              (fun u => code (h * (32 * rpc) + j * (32 * rpc) + u)) = some word
            ∧ word < 2 ^ 32
            ∧ exportedWordLo (t.row r) (t.row (t.next r)) pi = ((word % 65536 : ℕ) : Fp)
            ∧ exportedWordHi (t.row r) (t.row (t.next r)) pi = ((word / 65536 : ℕ) : Fp))
        ∧ ∃ n : ℕ, exportedSkips (t.row r) (t.row (t.next r)) pi = (n : Fp) ∧ n ≤ 32 * rpc
            ∧ Spec.censusSkips (32 * rpc) (fun u => code (i * (32 * rpc) + u))
                (fun u => code (h * (32 * rpc) + j * (32 * rpc) + u))
                (fun u => lam (i * (32 * rpc) + u))
                (fun u => lam (h * (32 * rpc) + j * (32 * rpc) + u)) ≤ n
```

In words. Let `k = 32·rpc`. `code m` and `lam m` are InputQuant's committed operand code and
lambda at flat index `m`: A's element `(i, u)` at `i·k + u`, B's element `(j, u)` at
`h·k + j·k + u`. Take any trace `t` (any number of rows of field elements) and public inputs
`pi` such that:

- `hC`: every one of the 243 extracted constraints vanishes on every row its kind applies to,
  with the cyclic successor as next row;
- `hL`: on every row, every one of the 154 extracted lookups whose filter is 1 has its tuple in
  the table (`Holds`);
- `hOp`: on every row, every operand-channel instance whose filter is 1 sends a tuple that
  InputQuant offers;
- `hbytes`, `hlam`: InputQuant's codes are bytes and its lambdas are below `2^16`. These are
  properties of InputQuant's data, taken as hypotheses and not proved here. The bytes come from
  DOWNSCALEREWRITE's lookup on InputQuant's side; the derivation of the lambda bound from
  InputQuant's lookups is informal (`tensix/stark/reviews/REVIEW-3.md`, F4);
- `hpi0..3`: the public inputs are `[rpc, w, h·w, h·k]`;
- `hn`, `hrpcP`, `hhw`, `hsize`: the trace height, `rpc`, `h·w` and `h·k + w·k` are below the
  modulus `p`. They follow from the protocol's parameter ranges (`k ≤ 65536`, `h·w ≤ 2048`,
  trace heights at most `2^22`), which give at most `2^28` for the largest.

Then every row `r` that exports on the cell-result channel (filter 1) carries the key `i·w + j`
of a cell with `i < h`, `j < w`; `CELL` of row `i` of A and row `j` of B is defined (no operand of
the cell is rejected) and is a 32-bit word whose 16-bit halves are the exported limbs; and the
exported skip count is a natural `n ≤ k` that is at least the number of summands the
specification's census calls skippable. `0 < w` and `32 | k` are not hypotheses: `k = 32·rpc` by
construction, and the constraints force `0 < h·w` (`sched_zero`).

### Definitions the statement uses

From `Trace.lean` (verbatim):

```lean
structure Trace where
  n : ℕ
  row : ℕ → Row Fp

def Trace.next (t : Trace) (r : ℕ) : ℕ := (r + 1) % t.n

def KindAppliesAt (kd : Air.Kind) (n r : ℕ) : Prop :=
  match kd with
  | .everyRow => True
  | .transition => r + 1 < n
  | .firstRow => r = 0
  | .lastRow => r + 1 = n

def Trace.SatisfiesConstraints (t : Trace) (pi : Row Fp) : Prop :=
  ∀ r < t.n, ∀ i < Air.numConstraints, KindAppliesAt (Air.kind i) t.n r →
    Air.constraint i (t.row r) (t.row (t.next r)) pi = 0

def Trace.SatisfiesLookups (t : Trace) (pi : Row Fp) : Prop :=
  ∀ r < t.n, ∀ i < Air.numLookups, (Air.lookup i (t.row r) (t.row (t.next r)) pi).Holds
```

From `Lookups.lean`: `Holds lk := lk.filter = 1 → InTable lk.table lk.keys lk.values`, and
`InTable` says: RANGE16, the key is some `n < 2^16`; BYTES2, two bytes; TENSIXSHIFT, key
`d ≤ 255` and value `2^min(d, 29)`; WIDTH32, key `w ∈ [1, 32]` and values
`(2^(w−24), 2^(24−w))` with truncated subtraction; TENSIXALIGN, key `a + 256·b + 65536·s` for bytes
`a, b` and `s < 36`, values `tensixAlignRow a b s`, a transcription of `luts/tensix.rs:33-113`.
Any other shape is `False`.

From `Channels.lean` (verbatim):

```lean
def OperandPairIndex (H W K m : ℕ) : Prop :=
  (2 ∣ m ∧ m < H * K) ∨ (H * K ≤ m ∧ 2 ∣ (m - H * K) ∧ m - H * K < W * K)

def operandTuple (code lam : ℕ → ℕ) (m : ℕ) : List Fp :=
  [(m : Fp), ((code m + 256 * code (m + 1) : ℕ) : Fp), (lam m : Fp), (lam (m + 1) : Fp)]

def OperandChannel (H W K : ℕ) (code lam : ℕ → ℕ) (lv nv pi : Row Fp) : Prop :=
  ∀ i < numOperandLooking, (operandLooking i lv nv pi).filter = 1 →
    ∃ m, OperandPairIndex H W K m ∧ (operandLooking i lv nv pi).columns = operandTuple code lam m

def OperandCodesAreBytes (code : ℕ → ℕ) : Prop := ∀ m, code m < 256

def Exports (lv nv pi : Row Fp) : Prop := (cellResultLooked lv nv pi).filter = 1
```

`exportedKey`, `exportedWordLo`, `exportedWordHi`, `exportedSkips` are columns 0 to 3 of
`cellResultLooked`. The offered tuples are read off InputQuant's looked side
(`input_quant_stark/ctl.rs:139-171` and the constraints fixing its index, parity and liveness
columns, cited in `Channels.lean`); that reading is part of the trusted statement.

`Spec.lean` is a hand transcription of `pip-9999.md`: `decode`, `liveProduct`, `laneMax`,
`alignA`, `lane` (one lane of 8 products), `stepCore` (everything in `STEP` after the lanes),
`step`, `cellPrefix`, `cell`, and for the census `productMag`, `fp32Mag`, `accMag`,
`cellMaxMag`, `laneAnchor`, `gridQ`, `skippable`, `censusSkips`. Each definition carries the PIP
pseudocode it transcribes. A rejected operand makes `step` and `cell` return `none`.
`SpecTests.lean` evaluates it in the kernel (`decide`) on 150 cases: 10 `DECODE` values, the
PIP's 4 inline step vectors and 6 inline cell vectors, 3 rejections, 13 census values of the
PIP's `cell_minus_one_k64` worked out by hand, and 113 of the recorded outputs of
`tensix/vectors/model_vectors.txt` (all 32 single products, all 48 steps, all 33 cells with
`k = 32`; the 25 cells with `k ≥ 1024` and the digests are not evaluated).

The statement also depends on generated definitions (`Air.constraint`, `Air.lookup`,
`Air.kind`, `Air.operandLooking`, `Air.cellResultLooked`, `Air.Col`), which are tested against
the Rust code, not proved (see the trust chain).

## Proof structure

| Group | Constraints used | Lookups used | Theorem (file) |
| --- | --- | --- | --- |
| MT0 schedule | 0–8, 10–21 | – | `schedule_sound` (ScheduleCore, Schedule) |
| MT1 products | – | 0–31 TENSIXALIGN | `lane_sound` (Lanes, LanesCore, AlignTable) |
| MT2 liveness, MT3 anchor | 54–59, 62–67, 70–75, 78–83 | 32–35 RC16 | `lane_sound` |
| MT4 lane terms | 60–61, 68–69, 76–77, 84–85 | 36–39 TENSIXSHIFT, 42–65 RC16 | `mt4_lane_term` (MT4, MT4Core) |
| MT5 accumulator term | 86–87, 108–109 | 40–41 TENSIXSHIFT, 66–77 RC16 | `mt5_acc_term` (MT5) |
| MT6, MT7 exponent, sum | 88–93, 110–115 | – | `step_sound` (Step) |
| MT8–MT10 width, rounding, carry | 94, 95, 97, 98, 100, 101; 116, 117, 119, 120, 122, 123 | 78–84, 86–92 WIDTH32, RC16 | `mt8to10_final_rounding` (MT8, MT8Core) |
| MT11 output, guard | 102–107, 124–129 | 85, 93 RC16 | `step_sound` |
| MT12 chaining | 130–135 | – | `acc_chain`, `acc_first`, `cell_invariant` (CellSound) |
| MT13 cell word | 136 (and 113) | 94–95 RC16 | `cell_word` (Main) |
| MT14 census bounds | 137–139 | 96–111 BYTES2, 112–121 RC16 | `census_row`, `ecell_next` (CensusRow) |
| MT15 skip flags | 144–239 | 122–153 RC16 | `census_row`; `not_skippable` (CensusCell) |
| MT16 skip count | 240–242 | – | `skips_first_row`, `skips_next_step`, `skips_next_reset` (CensusRow); `census_sound` (Final) |
| Operand channel | – | 32 looking instances | `operand_binding` (RowSound) |

Composition:

1. `schedule_sound`: by forward induction from row 0, every row `r` is step `stepIdx r` of cell
   `cellIdx r`; cells run row-major over `h × w`; the operand bases point at the cell's row of A
   and column of B; padding is the suffix of cells `≥ h·w`, one cell-final row each.
2. `operand_binding`: the operand channel plus the schedule's bases determine the 32 codes and
   32 lambdas of each side of a live row (the row's codes are bytes by `lane_sound`, the
   committed ones by `hbytes`, so the packed pair determines both).
3. `lane_sound` (per lane) and `step_sound` (per step): on any row satisfying its constraints
   and lookups, each lane holds the specification's `lane`, and each step maps a represented
   accumulator to the representation of `Spec.stepCore`.
4. `cell_invariant`: by induction over the rows of a cell (MT12), row `r` performs steps `2s` and
   `2s+1` of `CELL`; `cell_word` reads MT13 at the cell-final row;
   `matmul_tensix_value_sound` follows.
5. `census_row` (one row) → `census_cell_row`, `not_skippable`, `census_count` (whole cell) →
   `census_sound`; `matmul_tensix_sound` combines it with step 4.

Constraints the proof does not use. Listed by grepping the proof files for constraint and
lookup indices (direct, through the `constraint_at_N` lemmas and through index families such as
`54 + 8·l`), then confirmed by a build: in a scratch copy of the project, the bodies of exactly
these constraints were replaced by `0` and `Trace.next` was made non-cyclic (`r + 1`, so the last
row's every-row constraints read a row nobody constrains); `lake build TensixFormal.Final`
succeeded.

| Index | Constraint |
| --- | --- |
| 9 | MS7 (transition): at a cell boundary the position advances by one; implied by MS13/MS14 (20, 21) |
| 22–53 | MT1: `is_padding · product_exponent_j = 0` |
| 96, 118 | `sum_is_zero · round_up = 0`, steps 0 and 1 |
| 99, 121 | `sum_is_zero · round_carry = 0`, steps 0 and 1 |
| 140–143 | `grid_L · (1 − cell_nonzero) = 0` |

All 154 lookups are used. The 41 unused constraints are not needed for this statement; that
says nothing about whether they matter for other properties (completeness, padding rows). The
cyclic wrap of every-row constraints from the last row to row 0 is not used either.

## TENSIXALIGN

The table has 2,359,296 rows in a windowed layout and is not carried into Lean. It is tied in
three steps:

| Step | What | Trust level |
| --- | --- | --- |
| (i) | `tensixAlignRow` in `Lookups.lean` transcribes `tensix_align_row` of `luts/tensix.rs` in the Rust's own terms (its own decoder, `TensixProduct`, rounding by shifts). `InTable` uses it. | Hand transcription; superseded in effect by (ii). |
| (ii) | Rust test `tensix_align_text_is_the_recorded_one` evaluates, for every TENSIXALIGN slot, the slot's looked columns (`lut_slot_layout(..).looked_columns()`, checked to be the looked side the CTL batch assembles) on every committed row, and writes one line `key A E a b binade` per tuple sorted by key; it checks that the keys are exactly `0 … 36·2^16 − 1`, and the dump records the text's sha256 and count. `CheckAlign.lean` prints the same text from `tensixAlignRow`; `tools/check.sh` compares the hashes. | Exhaustive, outside the kernel: relies on the Rust code, Lean's interpreter and sha256. |
| (iii) | `AlignTable.lean` proves that `tensixAlignRow a b s` is the specification's `DECODE`, the product `16·qa·qb` with exponent `Ea + Eb + 19`, the aligned product `A_j` at shift `s`, and the binade `floor(log2 |x·y|) + 139` (`tensixAlignRow_alignSpec`, `inTable_tensixAlign`). One `decide +kernel` over the 256 codes relates the two decoders; the rest is arithmetic over `(q, E)`. | Kernel-checked. |

## Trust chain

What a reader has to trust:

1. **Lean's kernel** and the axioms `propext`, `Classical.choice`, `Quot.sound`. `tools/check.sh`
   fails on any `sorry`, `native_decide`, `axiom` declaration, `implemented_by` or `unsafe` in the
   Lean sources, and on any other axiom in the `#print axioms` output. One line is allow-listed,
   by file and exact content, and must occur exactly once: the `nat_tree%` elaborator in
   `TraceSmallFast.lean` runs `unsafe evalExpr` at elaboration time to turn the generated trace
   arrays into balanced search trees. Nothing about it is trusted: the kernel proves the trees
   equal to the generated arrays (`traceSmallRows_toList`, `codes_toList`, `lams_toList`), and
   the axiom audit of the non-vacuity theorems shows no further axiom entered the proofs.
2. **The extractor and the generators** (tested, not proved). The Rust constraint function
   `eval_matmul_tensix_constraints` is generic over an evaluator; the extractor runs it over
   symbolic values. The lookup inventory is dumped from starky's public `Column`/`Filter`
   accessors. starky's `TableWithColumns` has no accessors, so the two channel halves are
   recovered by parsing its `Debug` output, rebuilding them with starky's constructors and
   asserting that the rebuilt object prints identically. `gen_lean.py` (282 lines) and
   `gen_trace.py` (76 lines) print the dump as Lean. All of this is cross-checked at random points
   (below).
3. **The trusted statement files**: `Spec.lean` against `pip-9999.md`; `Lookups.lean`,
   `Trace.lean`, `Channels.lean`, `Field.lean`, `Row` in `Model.lean`; the statement of
   `matmul_tensix_sound`.
4. **The meaning of lookups and channels.** The logUp / cross-table argument and the counting
   argument that turns its multiset identity into "a looking tuple with filter 1 equals a looked
   tuple" are outside this development; `Holds` and `OperandChannel` take that conclusion as
   given.
5. **The committed tables.** TENSIXSHIFT and WIDTH32: every committed row (as
   `lut_precommitted_values` produces them) is proved in the kernel to be a row of the Lean row
   function. RANGE16: a Rust assertion that it is the ramp `0 … 2^16 − 1`. BYTES2: transcribed,
   not tied. TENSIXALIGN: the exhaustive test above. For all but TENSIXALIGN, how the lookup
   argument reads a committed row is outside.
6. **Everything outside the table**: STARK and FRI and their soundness error, the other tables
   (InputQuant, XorFold, the LUT tables as AIRs), the recursion wrapper, the Rust compiler and the
   build, and that the deployed verifier is built from this source.
7. **The specification against the hardware**: `Spec.lean` is the PIP, and the PIP's vectors
   are recorded on silicon; that the PIP describes the hardware in general is not addressed.

## What is not proved, or left outside

- That every cell is exported exactly once, and XorFold's budget check on the skip counts. The
  theorem is about each exported tuple; the skip count is only bounded below (a larger count can
  only fail the budget check, which is outside).
- Completeness: that an honest trace exists for every input. Only one small honest trace is
  checked; see Non-vacuity.
- The recursive verifier's path `eval_ext_circuit` (same constraint function, circuit-building
  evaluator).
- Filters other than 0 or 1 have no meaning in `Holds` and `OperandChannel`. On a trace
  satisfying the constraints this does not arise: every factor of every filter of the table is
  proved to be a bit on every row (`is_padding`, `is_cell_final`: `SchedRow`; the steps'
  `sum_is_zero`: `step_sound`; `cell_nonzero` and the 32 skip flags: `census_row`), so all
  lookup filters, the operand filter `1 − is_padding` and the export filter
  `is_cell_final · (1 − is_padding)` take only the values 0 and 1.
- The two data hypotheses about InputQuant (`hbytes`, `hlam`).
- Uniqueness of witness columns: only `mt4_lane_term_unique`. The exported word is determined
  by the theorem; intermediate columns other than MT4's are not shown unique.
- The 41 unused constraints above.

### Non-vacuity

`NonVacuity.lean` (with the helper `TraceSmallFast.lean`) checks in the kernel that every
hypothesis of `matmul_tensix_sound` holds on the honest trace from the Rust witness generator
(`TraceSmall.lean`: `h = w = 2`, `k = 64`, `rpc = 2`, 128 rows, 8 live), with the trace's own
operand codes and lambdas as the committed data:

- `traceSmall_satisfiesConstraints`, `traceSmall_satisfiesLookups`,
  `traceSmall_operandChannel`; `codeSmall_bytes`, `lamSmall_lt`; the public inputs
  (`piSmall_values`). Each is a `decide +kernel` evaluation on a search-tree copy of the trace
  (Boolean checkers `lookupCheck`, `operandCheck` with soundness lemmas), transported to the
  generated arrays by `traceSmall_eq`, `codeSmall_eq`, `lamSmall_eq`.
- `traceSmall_lookup_filters`, `traceSmall_operand_filters`: every lookup and operand filter of
  the trace is 0 or 1, so no hypothesis is met because a filter takes another value.
- `matmul_tensix_sound_hypotheses_satisfiable`: all hypotheses at once, plus one exporting row.
- `traceSmall_cells`: the theorem instantiated on this trace; `traceSmall_exports`: rows 1, 3,
  5 and 7 export and no other row does.
- `traceSmall_cell_values`: for each of the 4 cells, derived through the theorem (not by running
  `Spec.cell`), `Spec.cell` equals the FP32 word the Rust code computed natively for that cell,
  and the specification's census count is at most the exported skip count.

This shows that the hypotheses are satisfiable and the conclusion is exercised for one small
instance. It is not completeness. `Witness.lean` and `ScheduleDemo.schedule_constraints_hold`
are earlier, smaller satisfiability checks for the MT4 and MT8 gadgets and the schedule.

## Findings

No soundness gap was found. Observations made on the way:

- `is_cell_final` has no direct bit constraint (no constraint contains `is_cell_final²`); it is
  forced to be a bit by MS4 to MS6 together with `is_padding` being a bit (`sched_final_bool`).
- MS7 (constraint 9) is redundant: the proof never uses it, MS13/MS14 give the same step.
- `0 < rpc` is a hypothesis; the forward schedule argument needs it, and the protocol has
  `k ≥ 32`.
- `0 < h·w` need not be assumed: row 0 is live, so the constraints force it.
- The exponent guard (RC16 of `254 − R`) bounds the output exponent only from above; the lower
  bound `R ≥ 86` on nonzero step outputs comes from the accumulator invariant (a live lane puts
  `X ≥ 109`, otherwise the step only rescales a normal destination), proved in `Step.lean`. MT5
  and MT7 rely on it.

## Rust and Lean describe the same polynomials

`formal_extract.rs` runs `eval_matmul_tensix_constraints` over symbolic values (one variable per
local column, next-row column and public input) and writes each constraint as a canonical
polynomial with its kind, taken from the consumer method it went to; lookups and channel halves
are dumped as described in the trust chain; column names come from the Rust column map (all 375
named once). The dump is checked in next to the test (`dump_is_the_checked_in_copy` fails when
anything in it changes); `gen_lean.py` records its sha256 in `Generated.lean`, and `check.sh`
verifies the hash and that regenerating gives the same file. The theorems take the generated
objects as hypotheses; there is no hand-written copy of a constraint in the proofs.

Counts: 243 constraints (227 every-row, 10 first-row, 6 transition, no last-row); 154 lookups
(98 RANGE16, 32 TENSIXALIGN, 16 BYTES2, 6 TENSIXSHIFT, 2 WIDTH32); 32 operand-channel looking
instances and 1 cell-result looked half. Degree at most 3 in the columns (constraint 13
multiplies a degree-3 term by a public input).

Cross-checks at random points (random values for the 375 local columns, the 375 next-row
columns and the 4 public inputs; not an honest trace). Rust, `dump_agrees_with_the_prover_evaluation`:
(a) each dumped polynomial against the constraint function run over field values, with kind and
count; (b) the polynomials folded with a random `alpha` and random row selectors against the
accumulator of the real `eval_packed_generic`; (c) each lookup and channel expression against
starky's `Column::eval_table` / `Filter::eval_table`. Lean, `Check.lean`: the generated
definitions over `ZMod p` against (a) and (c), plus counts, kinds, tables, column names and the
modulus. 64 points with a fixed seed (the point file here); a run with 1000 points from an
operating-system seed passed on the earlier dump and is not recorded for the present one.

Probability bound. A dumped polynomial and the true one have total degree at most 4 in the 754
variables. If they differ, they agree at a uniformly random point with probability at most
`4/p < 2^-62` (Schwartz–Zippel). The sampler maps a 64-bit word into the field, which makes some
values twice as likely as others, so the bound per point is `2^-61`; for `N` independent points
`2^(-61·N)`, i.e. `2^-3904` for 64 points. For check (b) the folded expression has degree at most
247 in the point and `alpha`, giving `2^-55` per point. The same `2^-61` per point holds for the
Lean-side check. The bound assumes points chosen independently of the code; with the fixed seed
this is a pseudorandom stream fixed in advance, and the seed can be changed.

## How to reproduce

```
# Rust side (a checkout of this branch, tensix-pip; directory zk-pow):
cargo test --release --lib formal_extract
# write a fresh dump, point file and small trace; optionally fresh random points
TENSIX_FORMAL_OUT=<dir> TENSIX_FORMAL_SEED=<u64> TENSIX_FORMAL_POINTS=<n> cargo test --release --lib formal_extract
# write the TENSIXALIGN text whose hash the dump records
TENSIX_FORMAL_ALIGN_OUT=<file> cargo test --release --lib formal_extract::tensix_align_text_is_the_recorded_one

# Lean side (tensix/formal):
cd lean && lake exe cache get && cd ..
PATH=$HOME/.elan/bin:$PATH sh tools/check.sh
```

`tools/check.sh` output (`results/check.txt`):

```
generated files: match the dump (sha256 0ae96b63ee841b5551647fca352fcfec59c257f72dac9d3971d20930c2a04da3) and the trace (sha256 9eeb88162702965b3b78d08169ed5c7b073ece4bb5be9ebb670509e6bd734526)
OK: 36 .lean files contain no sorry, native_decide, axiom declaration, implemented_by or unsafe, except the allow-listed unsafe evalExpr of TraceSmallFast.lean
info: TensixFormal/Audit.lean:11:0: 'TensixFormal.matmul_tensix_sound' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:12:0: 'TensixFormal.matmul_tensix_value_sound' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:13:0: 'TensixFormal.census_sound' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:15:0: 'TensixFormal.schedule_sound' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:16:0: 'TensixFormal.operand_binding' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:17:0: 'TensixFormal.cell_invariant' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:18:0: 'TensixFormal.cell_word' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:19:0: 'TensixFormal.lane_sound' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:20:0: 'TensixFormal.step_sound' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:21:0: 'TensixFormal.census_row' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:22:0: 'TensixFormal.census_cell_row' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:23:0: 'TensixFormal.not_skippable' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:25:0: 'TensixFormal.mt4_lane_term' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:26:0: 'TensixFormal.mt4_lane_term_unique' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:27:0: 'TensixFormal.mt5_acc_term' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:28:0: 'TensixFormal.mt8to10_final_rounding' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:29:0: 'TensixFormal.specLaneTerm_floor' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:31:0: 'TensixFormal.decodeAgrees_all' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:32:0: 'TensixFormal.tensixAlignRow_live' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:33:0: 'TensixFormal.tensixAlignRow_alignSpec' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:34:0: 'TensixFormal.inTable_tensixAlign' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:36:0: 'TensixFormal.glP_prime' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:37:0: 'TensixFormal.layout_step_1' does not depend on any axioms
info: TensixFormal/Audit.lean:38:0: 'TensixFormal.tableTensixShift_rows' depends on axioms: [propext, Quot.sound]
info: TensixFormal/Audit.lean:39:0: 'TensixFormal.tableWidth32_rows' depends on axioms: [propext, Quot.sound]
info: TensixFormal/Audit.lean:41:0: 'TensixFormal.mt4_hypotheses_satisfiable' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:42:0: 'TensixFormal.mt8to10_hypotheses_satisfiable' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:43:0: 'TensixFormal.ScheduleDemo.schedule_constraints_hold' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:45:0: 'TensixFormal.matmul_tensix_sound_hypotheses_satisfiable' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:46:0: 'TensixFormal.traceSmall_cells' depends on axioms: [propext, Classical.choice, Quot.sound]
info: TensixFormal/Audit.lean:47:0: 'TensixFormal.traceSmall_cell_values' depends on axioms: [propext, Classical.choice, Quot.sound]
Build completed successfully (18318 jobs).
OK: 31 axiom reports, none beyond propext, Classical.choice, Quot.sound
OK: 243 constraints, 154 lookups and 33 channel halves agree at 64 points (15552 constraint values, 11968 lookup and channel tuples)
OK: small honest trace (128 rows, 8 live): 29828 constraint applications by kind all vanish; 256 operand tuples match the operands; 4 cell exports match the native cell words
OK: TENSIXALIGN: the Lean row function over a, b < 256, s < 36 gives the committed table's 2359296 tuples (sha256 08527dafbaa163c3d731a4745e208890cd02b35858eba33dd67103b057bf5a6e, 8 s)
```

### Sizes and times

| Item | Size |
| --- | --- |
| Hand-written Lean, trusted statement files (Spec, Lookups, Trace, Channels, Field, Model) | 896 lines, including proofs they contain (tie theorems, cell bookkeeping, primality) |
| Hand-written Lean, proof files (20 files, Layout to Final) | 3,811 lines |
| Hand-written Lean, tests, non-vacuity and audit (SpecTests, Witness, TraceSmallFast, NonVacuity, Audit) | 1,031 lines |
| `Check.lean`, `CheckAlign.lean`, root module | 231 lines |
| Generated Lean | 6,013 (`Generated.lean`) + 170 (`TraceSmall.lean`) lines |
| Rust extraction module | 1,304 lines, test-only |
| Generators and check script | 410 lines |
| Project build from clean (fresh copy, Mathlib from the cache) | 3 min 16 s wall, peak 18.7 GB resident (NonVacuity) |
| Slowest files | `NonVacuity` 103 s, `TraceSmallFast` 44 s, `SpecTests` 9.5 s, `TraceSmall` 8.0 s, `MT8Core` 7.0 s |
| `tools/check.sh` on a built project | 19 s wall, of which the TENSIXALIGN comparison 8 s |

### Negative controls

| Change | Result |
| --- | --- |
| Rust: one term of the real AIR changed (`r' + bound + 1` to `r' + bound + r'` in `eval_term`), then reverted | `dump_is_the_checked_in_copy` fails; `dump_agrees_with_the_prover_evaluation` fails with "constraint 61 differs at point 0". After reverting, all tests pass. |
| Dump: 24 random single changes and one changed lookup coefficient (permanent test `cross_check_catches_single_term_changes`) | each one is rejected by the cross-check |
| Lean: one coefficient of `constraint_60` changed in `Generated.lean`, then regenerated | `check.sh`: "Generated.lean is not the generator's output for the dump"; `lake build`: the proof of `mt4_lane_term` fails; `Check.lean`: "MISMATCH: constraint 60 differs at point 0". Restored byte-identical. |
| TENSIXALIGN: the rounding changed in a copy of the row function | 63,504 lines of the printed text change and the sha256 differs from the recorded one |
| Channel: in a scratch copy, the key of `operandLooking_1` changed from `2 + 32·cell_step + base_a` to `3 + …` | `Check.lean`: "MISMATCH: channel half 1 differs at point 0"; `lake build TensixFormal.Final`: `RowSound.lean` fails (shape lemma of the operand instances) |
| Final theorem, constraint: in a scratch copy, the coefficient of `is_cell_final · f32_hi` in `constraint_136` (MT13) changed from 65536 to 65537 | `lake build TensixFormal.Final` fails in `Main.lean` at both `linear_combination` steps of `cell_word` (zero and normal word) |
| Final theorem, table: in a scratch copy, the TENSIXSHIFT cap in `Lookups.lean` changed from 29 to 30 | `tableTensixShift_rows` fails (`decide` against the committed rows). With that theorem disabled as well, `mt4_lane_term` (MT4.lean) and `mt5_acc_term` (MT5.lean) fail. |
| Final theorem, table: in a scratch copy, the RANGE16 bound in `InTable` changed from `2^16` to `2^16 + 1` | `MT4`, `MT5`, `MT8`, `Lanes` and `CensusRow` fail |

The scratch copies had their own build directory; the files in `lean/` were not modified
(sha256 of `Generated.lean`, `Lookups.lean`, `Trace.lean` identical before and after).
