# REVIEW-4: integration review of the Tensix device (byte 4) in the V4 verifier and multi-table STARK

Scope: `git diff 43a6e5f5 tensix-device` in a local worktree of the reference implementation (HEAD 18af358a, clean tree),
everything except the matmul AIR's row arithmetic (REVIEW-1, REVIEW-2) and its cross-row and
cross-table binding (REVIEW-3). Paths are relative to `zk-pow/src/v4/` unless they start with a
top-level directory. Date: 2026-12-08. Source trees were read only; scratch is `/tmp/tensix-review4/`.

## Verdict

Nothing in the diff changes what an H100 or B200 verifier accepts, and a device-4 certificate is
rejected by the node without reaching a panic or a circuit build. The plaintext Tensix port agrees
with the PIP text on every case I ran. The merge blockers a maintainer would raise are not
soundness bugs: the pool-facing plain-proof verifier accepts device 4 today with no gate (F1), the
recursion budget has 981 gates of headroom and no CI test (F2), and two doc comments contradict
the code (F5).

## What I ran

| Check | Result | Evidence |
| --- | --- | --- |
| Rebuilt the two-device cache at HEAD 18af358a (release, `--no-default-features`, 3 threads) | byte-identical to the baseline `/tmp/tensix-integ/v4_cache.bin` (2,624,474 bytes); H100 130,889 and B200 129,139 stage-1 gates, 7,537 stage-2 | `/tmp/tensix-review4/build_cache.log`, `/tmp/tensix-review4/out/v4_cache.bin` |
| `wrapper::tests::tensix_wrapper_fits_the_recursion_budget` (`--release --ignored`) | pass; stage 1 = 130,091 gates (2^17), stage 2 = 7,537 (2^13) | `/tmp/tensix-review4/budget_test.log` |
| PIP-text model against the Rust port | 0 mismatches on 55,440 cells (k = 32, 64, 96; 8 byte families including sparse, all-zero lanes, subnormals, cancelling pairs) with result word, every lane anchor and `e(M)`; 200,000 single steps with arbitrary accumulator bits; 4,560 NaN-code inputs rejected by both | `/tmp/tensix-review4/diff/` (`pip_model.py` written from the PIP only; `harness.rs` includes lines 628-923 of `api/utils.rs` verbatim, compiled with `-C overflow-checks=on`) |

The integration agent's own "after" cache (`/tmp/tensix-integ/after/v4_cache.bin`, 14:57) predates
four commits (ec0a4210, c7491aff, 0976aafa, d886ca94) and the bindings merge. My rebuild is at HEAD,
so the byte-identity claim now holds for the reviewed commit.

## Findings, by severity

### F1 (medium; policy gap, decide before merge) — plain-proof verification of device 4 is live in the pool-facing FFI and the Python module

- Location: `api/verify.rs:78` (`verify_plain_proof`), `zk-pow/bindings/go/src/v4/plain.rs:29`
  (`verify_plain_proof_v4_ffi`, "for the mining pool"), `py-pearl-mining/src/v4.rs:22`
  (`verify_plain_proof_v4`).
- Evidence: `PlainProofV4::from_bytes` decodes the job through `Device::try_from`, which accepts 4
  (`api/public_params.rs:230`). `verify_plain_proof` has no device check; it runs the Tensix replay
  and census and returns `Ok`. `tensix_tests.rs:649` proves this end to end. No in-tree Go code calls
  the FFI (the only caller is `miner/miner-base/tests/test_block_submission.py:219`), so the node is
  not affected, but any pool that validates shares with this symbol will credit Tensix shares that
  can never become a block, since `Fp8VerifierCache` rejects them (table below).
- Also ungated: `Fp8Prover::setup(Device::Tensix)` and `prove` (`api/zk.rs:257,300`) build a Tensix
  setup on the fly, and Python `Fp8Verifier.generate(public_data)` (`ffi/py_v4.rs:165`) compiles a
  Tensix verifier from a device-4 statement. Both are prover-side or explicit caller actions.
- The PIP's Activation section says TENSIX "MUST NOT be accepted before the chosen height". The
  code has no height parameter for a device: the only switch is whether the cache holds a setup.
- Fix: either gate the two share entry points on `Device::ALL.contains(&device)` (same rule as
  `mine_v4`, `bindings/go/src/v4/mine.rs:51`) and keep `verify_plain_proof` itself open for library
  users, or state in the PR that pool share validation of device 4 is intended. Test: FFI test in
  `bindings/go/src/v4/plain.rs` that a mined Tensix proof returns 1 with the gate's message.

### F2 (medium; test gap) — the Tensix recursion budget is checked only by an ignored test

- Location: `circuit/wrapper.rs:304,330` (`debug_assert!` only), `circuit/wrapper.rs:751-765`
  (`#[ignore]`).
- Evidence: stage 1 is 130,091 gates of 131,072 (headroom 981; I reproduced the number). A release
  build that exceeds it silently becomes 2^18 rows. For H100 and B200 the pinned cache digest
  catches this; Tensix has no cache entry, so nothing in CI does.
- Fix: until a Tensix setup is pinned, run this test in the release CI job that already builds the
  cache (it took 11 s here), and assert the gate count against a named constant so that growth is
  a visible diff. Turning the two `debug_assert!` into `ensure!` would cover all devices.

### F3 (low; fail-closed coverage) — no test sends a device-4 certificate through the embedded cache or the Go node

- Location: `api/tensix_tests.rs:348` uses `Fp8VerifierCache::default()` (empty);
  `api/zk/tests/proof_pipeline_tests.rs:262` and `node/zkpow/fp8_test.go:74` loop the cached devices
  only; the test with a real one-device cache (`proof_pipeline_tests.rs:150`) is `#[ignore]`.
- Fix: in `embedded_cache_verifies_the_committed_go_fixtures`, set the device byte of each committed
  fixture's public data to 4 and expect "no cached fp8 verifier setup for Tensix"; the same in
  `fp8_test.go` expecting a rejection. Neither needs a proof.

### F4 (low; coupling) — Tensix reads Hopper's threshold table on the strength of a unit test

- Location: `circuit/scale_stark/ctl.rs:538-544`; table rows are generated with `Device::H100`
  (`circuit/luts/stark.rs:254-264`), while the Tensix Scale trace uses
  `noise_coverage_row_parameters(Device::Tensix, ..)` (`circuit/scale_stark/stark.rs:473`).
- Evidence: equality of `lg2_delta` and `downscale_g` with Hopper is asserted only in
  `api/tensix_tests.rs:322`. The PIP marks these constants as "proposed for review" with an
  alternative. If they change, the plaintext verifier follows and the STARK keeps Hopper's table.
- Fix: `const _: () = assert!(..)` on the two equalities next to the match arm.

### F5 (low; documentation that contradicts the code)

- `api/public_params.rs:156-157`: "Plaintext verification only: the STARK backend has no arm for
  it yet." The backend is wired; line 165 of the same file says the opposite.
- `api/tensix_tests.rs:345-346`: "rejected before it is decoded". The statement is decoded, its
  ancestry and public jackpot are checked, and then the cache lookup fails (`api/zk.rs:424-425`).
- `circuit/matmul_tensix/mod.rs:4-5`, `columns.rs:15`, `stark.rs` header and one inline comment
  point to `DESIGN.md` "next to this module's canonical copy" and to "remaining work". No such file
  is in the repository.
- `Device::ALL_PLAIN` (`api/public_params.rs:165-167`) is documented as "every device with plain
  and STARK verification"; the name says plain only. `Device::ALL` now means "has a cached setup".
  Suggest `ALL` -> `CACHED` or `ALL_PLAIN` -> `IMPLEMENTED`.

### F6 (low; code quality)

- Production code used only by tests: `MatmulStarkTensix::generate_witness`, `TensixLookupCounts`
  with `count_row` (about 170 lines, a second hand-written copy of the lookup inventory),
  `TensixCensus`, `TensixWitness` (`circuit/matmul_tensix/witness.rs:34-290`; the driver calls only
  `generate_columns`, `driver.rs:341`); `DeviceArithmetic::for_device` (`api/cpu_b.rs:54`, no
  caller; `py-pearl-mining/src/cpu_b.rs:131` builds the struct by hand);
  `TENSIX_MATMUL_LUT_TABLES` (`circuit/luts/tensix.rs:152`); `Tensix::lane`, `step`, `cell`,
  `lane_pair_result` and `mine_with_rng` are new `pub` API with test callers only.
- `circuit/matmul_tensix/review_tests.rs` is 3,608 lines whose names and comments follow the review
  history ("Review 3:", `r1`..`r8`, `review3::m1`). A maintainer will ask for behaviour names.
- `circuit/matmul_tensix/stark.rs:69`: `LANE_ANCHOR_GRID_OFFSET = 157 - 10 - ..` repeats two
  literals. The assert at :71 ties the 10 to `fp8_window_bits`; nothing ties 157 to
  `GRID_EXPONENT_BIAS` (`circuit/unpredictability.rs`).
- `circuit/driver.rs:1760`: the Scale public-input tamper now runs for `device != H100`. The reason
  H100 is skipped is not stated upstream either; with Tensix sharing Hopper's table the reader
  cannot tell which side Tensix belongs on. It passes for Tensix, which is the stricter choice.
- `miner/miner-base/src/miner_base/block_submission.py:54`: a Tensix job fails with a bare
  `KeyError`, by comment. The other two Python sites raise `NotImplementedError` with a message.
- No added comment cites an issue or PR number.

### F7 (informational) — hazards that are not reachable today

- `Device` derives serde (`api/public_params.rs:150`). A serde encoding of `Tensix` is variant
  index 2 or the name, not 4. Every wire path uses `as u8` and `TryFrom<u8>` (`public_params.rs:448,
  1110`; `circuit_utils.rs:111,126`), so nothing depends on it; index 2 is the byte the PIP reserves
  for Ada.
- `Tensix::lane_pair_result` (`api/utils.rs:790`) is `pub` and takes a `TensixLane` with public
  fields. With a `sum` outside the replay's range, `lane.sum << 13` and `mag << (28 - top)`
  (`:813`) overflow: a panic in debug, a masked shift in release (`overflow-checks` is not set in
  any release profile of `zk-pow`, `zk-pow/bindings/go` or `plonky2`). From proof bytes the bound is
  `|S_L| <= 28,800`, `mag < 2^29`, `top <= 28`, so the replay cannot reach it.
- `Fp8VerifierCache::from_bytes` now accepts an entry keyed 4 (`circuit_utils.rs:111`). The Go
  binding still requires exactly `Device::ALL` (`bindings/go/src/v4/mod.rs:29`) and the embedded
  bytes are digest-pinned.

## 1. Existing devices: every shared hunk

Classes: (a) new arm or new item only, (b) refactor claimed behaviour-preserving, (c) behaviour change.
"Cache" = covered by the byte-identical rebuild; the cache covers circuits and LUT caps, not the
plaintext verifier, the verifier's native expected public inputs, or the prover's witness path.

| File and hunk | Class | Verdict | Covered by cache |
| --- | --- | --- | --- |
| `api/public_params.rs` `Device::Tensix = 4`, `TryFrom` arm, `lg2_delta`, `fp8_window_bits`, `downscale_g` arms, `ALL_PLAIN` | (a) | H100/B200 arms textually unchanged | n/a |
| `api/public_params.rs` `Device::try_from(4)` now `Ok` | (c) for byte 4 only | intended; see section 2 | no |
| `api/utils.rs` dispatch arm, `Tensix` impl | (a) | no line of `H100`/`B200` replay touched | no |
| `api/jackpot_policy.rs` `census_counts` split into `census_grids` + loop | (b) | verified side by side: old `window_terms = if H100 {128} else {k}` equals `census_window_terms`; loop body identical; `a_prime`/`b_prime` moved into the B200 arm, their only user; lambda computation and return value unchanged | no (plaintext); covered by the existing policy tests and fixtures |
| `api/mine.rs` `mine` -> `mine_with_rng` | (b) | same generator, created earlier but first drawn at the same point; draws identical | no |
| `api/quantization.rs`, `api/zk.rs`, `circuit/unpredictability.rs` | (a), tests and one doc line | | n/a |
| `api/cpu_b.rs` `DeviceArithmetic::for_device` | (a) | unused in production (F6) | n/a |
| `circuit/ctl.rs` Tensix arms; `lut_tables` early return; `lut_for_device` `unreachable!()` | (a) | the H100/B200 body after the early return is unchanged; `lut_for_device` has no caller other than `lut_tables` (`ctl.rs:157-169`), so the `unreachable!` cannot be hit | yes |
| `circuit/ctl.rs` assertion in `lut_cross_table_lookups` | (b) + new panic site | counts looking instances per listed table against the inventory total; correct while the list has no duplicates (it has none). Runs in every `Fp8System::new`, so also on the verify path; it did not fire for H100/B200 in my rebuild and the totals 602/595/637 are pinned in `all_ctls_assemble` | yes (the build would have panicked) |
| `circuit/luts/mod.rs` `LutTable::{TensixAlign, TensixShift}` inserted after `Width32` | (b) | `LutTable` derives `Ord`/`Hash`, no serde, never cast to an integer. Ordering is used at `driver.rs:893` and `luts/witness.rs:289` (sort + dedup) and as a `BTreeMap` key at `witness.rs:303`; inserting variants keeps the relative order of the old ones, so both are unchanged for H100/B200 | circuits yes; the two sort sites are prover-side, not covered, verified by reading |
| `circuit/luts/columns.rs` `align_window` | (b) | old `shift` 7/19 and `slot <= shift + 7`; new `(7, 8)`/`(19, 8)` and `slot < shift + stored`: same. Columns 9, 10, 11 = `stored + 1..3` with `stored = 8`: same | yes |
| `circuit/luts/stark.rs` precommitted loop `1..8` -> `1..stored` | (b) | same for `stored = 8` | yes |
| `circuit/luts/{columns,stark,witness}.rs` other arms | (a) | wildcard arms (`num_slots`, `num_key_columns`, `generate` arity, `resolve`) give `TensixShift` the single-slot defaults, as intended | yes |
| `circuit/luts/witness.rs` `resolve(..)` split into `resolved` + `map_err` | (b) | identical without `cfg(test)` | no (prover); read |
| `circuit/scale_stark/ctl.rs` threshold arm | (a) | | yes |
| `circuit/scale_stark/stark.rs` const asserts | (a) | | n/a |
| `circuit/scale_stark/stark.rs` `dead_limit`: `JackpotPolicy::default()` -> `for_device(self.device)` | (b) | `default()` is `for_device(B200)` (`jackpot_policy.rs:74`); `for_device` sets the same `tau_idle`, `eps_idle`, `rms_min_*` for every device (`:82-90`); `dead_limit` reads only `tau_idle` and `eps_idle`. Identical today | no: `DEAD_LIMIT` is a public input the verifier computes natively. Covered for the two fixture geometries by `embedded_cache_verifies_the_committed_go_fixtures` in the integration's embedded run (15:21, after the commit) |
| `circuit/driver.rs`, `circuit/wrapper.rs`, `circuit/consistency.rs` arms | (a) | | yes |
| `circuit/driver.rs` `matmul_forgery`, `skip_unserved` | (a), `cfg(test)` | section 3 | n/a |
| `circuit/driver.rs:1760` tamper `== B200` -> `!= H100` | test only | same set for the old devices | n/a |
| `circuit/input_quant_stark`, `luts/tests.rs` | tests | | n/a |
| `bindings/go/src/v4/mine.rs` `ensure!(Device::ALL.contains(..))` | (c) for byte 4 only | error text changes from "unsupported Device discriminant: 4" to "Tensix has no setup in the shipped verifier cache"; both return 2 | no |
| `node/zkpow/miner_v4.go`, `device.go`, `blockchain/solve.go` | (b) + (c) message | range check 0..1 became `checkMineDevice`; 0 and 1 pass as before; 4 gets its own message | no |
| `node/zkpow/zkpow_stub.go` | (c) minor | the stub now reports a bad device before "build with -tags zkpow" | no |
| `miner/**` Python | (a) | `prepare_b_cpu` raises `NotImplementedError` for TENSIX before the old `ValueError` path | no |

`Device` serde indices: H100 = 0 and B200 = 1 are unchanged; Tensix takes index 2 (F7).

## 2. Fail-closed trace for device byte 4

| Entry point | Path | Outcome |
| --- | --- | --- |
| Node block validation: `node/zkpow/verify.go:244` -> `verify_zk_proof_v4` (`bindings/go/src/v4/verify.rs:64`) -> `Fp8VerifierCache::verify_share` (`api/zk.rs:416`) | decode (ok), `check_ancestry`, `check_public_jackpot`, then `verifier_for_statement` (`api/zk.rs:387-391`) | returns 1, "no cached fp8 verifier setup for Tensix; regenerate v4_cache.bin with build_cache". `Fp8Job::derive` is not reached; nothing is compiled; no noise replay runs |
| Same, bytes 2, 3, 5..255 | `Device::try_from` | returns 1, "unsupported Device discriminant" (unchanged) |
| `Fp8VerifierCache::verify_block` (Rust API) | as above | `Err`, same message |
| `Fp8Verifier::verify_block` / `verify_share` on one setup (Rust, Python `Fp8Verifier`) | derives the Tensix job, then verifies against the given circuit | `Err` under an H100/B200 setup (device public input and circuit differ; tested at STARK level in `proof_pipeline_tests.rs:134`, wrapped only in the ignored test). Accepts under a Tensix setup the caller built: intended |
| Node mining: `MineV4` (`node/zkpow/miner_v4.go:29`) | `checkMineDevice` | error "V4 device 4 (Tensix) is not enabled on this node: no verifier setup"; FFI not called |
| `mine_v4` FFI directly (`bindings/go/src/v4/mine.rs:50-54`) | `ensure!(Device::ALL.contains(..))` | returns 2, before mining or setup |
| `verify_plain_proof_v4_ffi` (pool) | `verify_plain_proof` | **accepts a valid Tensix plain proof (returns 0)**; F1 |
| Python `verify_plain_proof_v4`, `diagnose_jackpot_policy_v4` | same | **accepts**; F1 |
| Rust `mine(.., Device::Tensix)` | library | mines a Tensix plain proof (tested) |
| `Fp8Prover::setup` / `prove` / `warmup_prove` (Rust, Python `Fp8Prover`) | `Fp8ProverSetup::build` | **builds a Tensix setup on the fly and proves**; prover side only; the result is rejected by the node |
| `Fp8Verifier::generate` (Rust, Python, `build_cache`) | derives the job, compiles the wrapper | builds a Tensix verifier if asked. `build_cache` iterates `Device::ALL` and never asks |
| Python `prepare_b_cpu`, `_committed_tiles`, `_NATIVE_DEVICE` | | `NotImplementedError`, `NotImplementedError`, `KeyError` |
| `Fp8VerifierCache::from_bytes` with an entry keyed 4 | | loads; the Go binding then panics on `contains_all_devices` at first use (inside the lazy static), and the embedded digest pin fails first |

`has_stark_backend` and its `ensure!` in `Fp8Job::derive`: the stated argument ("the cache resolves
the setup first") is true only for `Fp8VerifierCache::verify_share`. The other callers
(`Fp8ProverSetup::build` `zk.rs:166`, `warmup` `:196`, `Fp8Verifier::generate` `:324`,
`Fp8Verifier::verify_share` `:363`, the three prove helpers `:770, :873, :909`) reach `derive` with a
Tensix statement directly. That is safe for a different reason: every device `match` now has a real
Tensix arm, so `derive` builds a working system. I found no `unimplemented!`, `todo!` or reachable
`unreachable!` in non-test code (`lut_for_device`'s arm is guarded by the early return; the
`unimplemented!` in `api/cpu_b.rs` and the `unreachable!`s in `proof_pipeline_tests.rs` are inside
tests). The removal is correct; the commit message's reason is not the one that holds.

## 3. Test-only hooks

- `Fp8System::matmul_forgery` and `type MatmulForgery`: `#[cfg(test)]` on the field
  (`driver.rs:398`), the alias (`:402`), the initialiser (`:541`), both statements of the call site
  (`:806, :808`) and the lenient switch (`:898`). `LutChecker::skip_unserved`: `#[cfg(test)]` on the
  field (`luts/witness.rs:213`), the initialiser (`:222`), the capture (`:314`) and the `continue`
  (`:348`). `matmul_tensix::forgery` is a `#[cfg(test)]` module (`mod.rs:9`). No use is outside a
  `cfg(test)` item or statement.
- The crate's features are `embedded_cache` and `pyo3` only; no `cfg(feature)`, `cfg(any(test, ..))`
  or `debug_assertions` gate touches these items. A dependent crate (the Go and Python bindings)
  compiles `zk-pow` without `cfg(test)`, so the hooks do not exist there.
- No `pub` signature differs between the two configurations. `LutChecker` is `pub` with a private
  `_phantom` field, so it cannot be built by literal outside the crate and the extra `pub(crate)`
  field is invisible; `Fp8System`'s fields are private; `LutChecker::new` and `Fp8System::new` have
  the same signatures. In a test build the non-forgery path differs from release only by a
  shadowing `let` and an `is_some()` check, and the control case "untouched trace"
  (`driver.rs:1616`) shows the hook alone leaves an honest proof valid.

## 4. Plaintext verifier against the PIP

Read line by line (`api/utils.rs:628-923`, `api/jackpot_policy.rs:289-394`,
`circuit/unpredictability.rs:376-396`) and tested independently (table above). No deviation found.

| PIP rule | Code | Verdict |
| --- | --- | --- |
| DECODE: reject 0x7F/0xFF | `ensure_tensix_codes` (`code & 0x7F == 0x7F`) on both whole operands before any arithmetic, in `lane`, `step` and the replay | equal |
| DECODE: zero, normal, subnormal | `TensixOperand::from_e4m3`: `exp = E + 127`, `srca_bits * srcb_bits = 2q * 8q = 16 qa qb` | equal; sign of zero ignored (`continue` before use) |
| `A_j`, ties away, zero from `s >= 13` | `(((P << 1) >> s) + 1) >> 1`, zero from `s >= 16` | equal: the nested floor is the PIP's, and for 13..15 the formula already gives 0 since `P < 2^12` |
| empty lane: `X_L = 0, S_L = 0` | `max_exp_sum = 0` -> `(0 - 127) & 0x3FF = 897 >= 512` -> zero lane, `anchor: None` | equal |
| `X_L` kept when `S_L = 0` | `exp` returned with `sum = 0` | equal |
| `U_L`, `W`, `min(.., 31)`, signed floor | `tensix_shift_round` with arithmetic `>>` on `i64`; `W` rounded on the magnitude then negated | equal |
| `X = 0` or `V = 0` -> `+0` | `if exp == 0 \|\| mag == 0 { return 0 }` | equal |
| normalise, round, carry, `R <= 0`, `R >= 255` | `mag << (28 - top)`, `(n >> 5) + ((n >> 4) & 1)`, carry | equal |
| CELL: `+0` start, `k/16` steps, `32 \| k` | `chunks(16)`, `k > 0 && k % 32 == 0`, `acc.is_none()` | equal |
| census `M_L` = exponent sum | `anchor = max_exp_sum - 254` | equal |
| census `e(M_ij)` over products and per-step accumulators | `m_cell = max(lane.product_binade.., finite_f32_binade(acc after each step))` | equal |
| `q`, `E_GRID`, omitted branches, zero cell | `grid_exponent_from_binades(Tensix, anchor, m_cell)`: 10 from `fp8_window_bits`, 18, +157; `(None, None) => 0` and `skip` requires `e_grid != 0` | equal |
| window = lane of 8 in `k` order | `census_window_terms = 8`; `lane_anchors` pushed step by step, lane 0 then 1 | equal |

Places where the two texts could be read differently (none reachable from a valid tile):

1. `R >= 255`: the PIP returns the infinity pattern; the Rust replay then fails with "Tensix
   replay overflowed FP32" (`utils.rs:905`). The PIP states this cannot occur in a cell
   (`|cell| <= 65536 * 448^2 < 2^34`).
2. An accumulator with exponent field 255 or 0 handed to the public `Tensix::step`: both treat 255
   as an ordinary exponent and 0 as zero. Agreed on 200,000 random accumulators.
3. `k` a multiple of 16 but not 32: the PIP defines CELL only for `32 | k`; Rust rejects.
4. The PIP says "largest magnitude" for `M_ij` and takes the binade; Rust takes the largest
   binade. Same number.
5. NaN codes: the operand codes reaching the replay are produced by the verifier
   (`f32_to_fp8_e4m3` saturates to 0x7E, `api/dtype.rs:80`; noise lines go through the same encoder),
   so the rejection is a guard, not a proof-controlled branch. Not confirmed: whether the strip
   rewrite (`api/quantization.rs:181`, exponent field from `alpha * l2`, mantissa `| 1`) can emit
   0x7F for an extreme row scale. If it can, plaintext and STARK both reject, which is consistent.

Widths and panics from untrusted bytes: all sums are `i64` with `|S_L| <= 28,800`, `mag < 2^29`;
shift amounts are `< 16`, `<= 31` and `28 - top >= 0`; `as i32` casts are on values in
`[-36, 17]`; `encode()` in `grid_exponent_from_binades` asserts `q + 157 > 0`, and the smallest
reachable value is `-18 - 18 + 157`. `finite_f32_binade(..).expect` is preceded by the finiteness
`ensure!`. Slices are indexed after the length `ensure!`s; `lane_unchecked`'s length check is a
`debug_assert!` but its callers pass 8-byte slices of checked 16-byte chunks. Every error is an
`Err`, which `verify_plain_proof` returns as a rejection; both FFIs also wrap in `catch_panic`.
`overflow-checks` is off in release (no profile sets it); my harness ran the extracted code with
it on and nothing overflowed.

## 5. Consensus surface once a Tensix setup is pinned

| Item | Value | Defined at | Explicit or incidental |
| --- | --- | --- | --- |
| Device byte | 4 | `api/public_params.rs:158` | explicit; tested |
| Wrapper public input `compiled_device` | 4 | `circuit/wrapper.rs:294` | derived from the enum value |
| Main table order | Blake3, InputQuant, Scale, Matmul, XorFold, Coefficient | `circuit/ctl.rs` `Table` | explicit, shared |
| LUT list and order (19) | RneRnd, Log16, Range16, Bytes2, Xor8, Qcast, Div448, TensixAlign, Width16, Pair128, Clamp22, Int8Dec, ExpInfo, TensixShift, Pow2D, Width32, Fp32Tools, DownscaleThresholdH100, DownscaleRewrite | `circuit/luts/tensix.rs:127-149` | explicit list; tested against B200's order |
| TensixAlign contents | key `a + 2^8 b + 2^16 shift`, 36 slots, 2^16 rows; values `(A, Ea+Eb+19, a, b, binade+139)`; NaN-code rows `(0, 2^32, a, b, 0)` | `circuit/luts/tensix.rs:20-116` | explicit; `2^32` and the zero binade of reject rows are free choices that enter the cap |
| TensixAlign stored columns | window `(4, 9)`, then exponent, a, binade | `circuit/luts/columns.rs:81-89, 214-234` | explicit constant, layout from shared code |
| TensixShift contents | keys 0..255, value `2^min(d, 29)` | `circuit/luts/tensix.rs:22, 119` | explicit; the cap 29 differs from the PIP's 31 and is justified by a const assert (`matmul_tensix/stark.rs:63`) |
| Scale threshold table | Hopper's rows | `circuit/scale_stark/ctl.rs:540` | **incidental**: follows from equal constants, not asserted (F4) |
| Matmul column order (375) | field order of `MatmulTensixColumnsView` | `circuit/matmul_tensix/columns.rs` | **incidental**: `repr(C)` struct order; only indices 0, 10 and 374 and the total are asserted |
| Matmul constraint set and order | MT1..MT16 + shared MS1..MS14 | `circuit/matmul_tensix/stark.rs` | code order; degree 3 pinned |
| Matmul public inputs | `[k/32, w, h*w, h*k]` | re-export of B200's, `matmul_tensix/columns.rs:170` | explicit, shared |
| Matmul LUT inventory (154) and its order | TensixAlign 32, TensixShift 6, Width32 2, Bytes2 16, Range16 98 | `circuit/matmul_tensix/ctl.rs:92-290` | **incidental**: push order of one function fixes the order of looking columns and logUp helpers; tests pin counts and areas `(375, 279, 21)`, not order |
| Inventory order across tables | Blake3, InputQuant, Scale, Matmul, XorFold, Coefficient | `circuit/ctl.rs:246-253` | code order, shared |
| CTL channel order (27) | 7 main, LUT 0..15, Coefficient, LUT 16..18 | `circuit/ctl.rs:205-236` | code order, shared |
| Operand and cell-result channels | columns and filters as B200 | `matmul_tensix/ctl.rs:58-107` | explicit |
| AIR offsets | `LANE_EXPONENT_OFFSET 108`, `LANE_TERM_LIFT 13`, `TERM_VALUE_OFFSET 2^28`, `OUTPUT_BINADE_OFFSET 12`, `LANE_ANCHOR_GRID_OFFSET 128`, `MAX_OUT_EXPONENT 254` | `matmul_tensix/stark.rs:57-76` | explicit; 157 is a repeated literal (F6) |
| Census | lane = 8 products, `fp8_window_bits 10`, `M_WINDOW_BITS 18`, bias 157, skip `< 128 E_GRID + 45952`, budget `k h w / 20` | `api/utils.rs:633`, `api/public_params.rs:193`, `circuit/unpredictability.rs` | explicit; in the PIP |
| Noise constants | `lg2_delta 0`, `downscale_g (0.105, 0.105)`, derived 384 and 14 | `api/public_params.rs` | explicit; in the PIP |
| Degree ranges, ladder, STARK and recursion config | shared | `circuit/driver.rs:140`, `config.rs` | shared, unchanged |
| Resulting artefacts | LUT cap, stage-1 and stage-2 verifier data, cache digest | `build_cache` | not pinned for Tensix today |

For the PIP: only the device byte, `MatMul_TENSIX`, the constants and the census are in the text.
Everything from "LUT list" down to "CTL channel order" is fixed by the reference implementation
alone; the PIP should say that the pinned setup digest is the normative definition of those. I did
not check how PIP-3 words this for the other devices.

## 6. Tests

| Question | Answer |
| --- | --- |
| (i) silent change to H100/B200 plaintext outputs | Upstream tests, unchanged: `api/utils.rs` `b200_matmul_fp8_matches_python_reference_vectors`, the `h100_replay_*` tests, `xor_fold_extract_matches_python_reference_vector`; `api/quantization.rs:451-452` pins one noise word, alpha, beta and a code per device; `api/quantization.rs` reference vectors. The noise product of both devices is also pinned through `embedded_cache_verifies_the_committed_go_fixtures`, which runs only with `--features embedded_cache`. Not pinned by a golden value: a full H100 `A' @ B'` tile, and the census skip count of either device (`plain_verifier_accepts_the_honest_fixture` uses a saturating target). The diff does not touch that code |
| (ii) Tensix LUT content change | `luts/tensix/tests.rs` `tensix_align_matches_the_replay_exhaustively` (every row against a separate port), `tensix_shift_matches_its_closed_form`, `rejected_codes_have_unbindable_rows`. No digest of the Tensix LUT cap is pinned; a change made to both the row function and the test port would pass. Missing: a pinned cap digest (cheap to add to the ignored precommitment test, or as a hash of `generate()` output in a default test) |
| (iii) Tensix table list order | `luts/tensix/tests.rs:402` `tensix_table_list_is_consistent` (position by position against B200's list) and `api/zk.rs:1140`. Present |
| (iv) recursion budget | only `wrapper::tests::tensix_wrapper_fits_the_recursion_budget`, `#[ignore]` (F2) |

Loops that skip Tensix because they iterate `Device::ALL` or a two-device list:

- Correct to skip (cached devices or no Tensix arithmetic): `bin/build_cache.rs:93`,
  `proof_pipeline_tests.rs:203, 264, 284, 393`, `api/cpu_b.rs:1102, 1134`, `circuit_utils.rs` cache tests.
- Device-generic, Tensix not covered: `api/public_params.rs:1625` (`envelope_launch_geometry_passes`),
  `api/public_params.rs:2087` (`admission_accepts_reference_profiles`),
  `circuit/scale_stark/stark.rs:2526` (dr/dos codes per device), `:3610`
  (`sigma_floor_gate_matches_native_policy_comparison`). Admission and the sigma floor do not branch
  on the device, so nothing is wrong, but these now pass without exercising the third device.
- None of the `ALL` loops is vacuous: the array still has two elements.

Ignored Tensix tests (never run in CI) and what each would catch:

| Test | Catches |
| --- | --- |
| `wrapper::tests::tensix_wrapper_fits_the_recursion_budget` | stage 1 above 2^17 or stage 2 above 2^13 |
| `proof_pipeline_tests::tensix_proof_rejects_under_another_device` | a wrapped Tensix proof accepted under the H100 setup or the converse; a cache without Tensix accepting. The only wrapped (recursive) Tensix test besides the next one |
| `proof_pipeline_tests::wrapped_api_roundtrip_and_tamper_rejection` (now three devices) | wrapped round trip and tamper rejection |
| `luts::tensix::tests::tensix_lut_precommitment_commits_all_tables_once` | the setup commitment of the Tensix list failing to build; it pins no digest |
| `matmul_tensix::prove_tests::{standalone_proof_measurement, large_trace_is_honest}` | measurements; the second checks constraints on a large trace |
| `review_tests::{r1, r3, r4, r5, r6, r7, r8}_*_full`, `review3::m1_multi_row_cheats_full` | larger runs of forgery searches whose reduced forms run by default |
| `bench_v4_prove` with `V4_BENCH_DEVICE=tensix` | timing only |

So no wrapped Tensix proof is produced or verified in CI; the default suite stops at the batch
STARK (`tensix_api_roundtrips_and_rejects_tampering`, `batch_proof_roundtrips_and_rejects_tampering`).

## 7. Duplicated arithmetic

| Copy | Location | Role |
| --- | --- | --- |
| Bit-field port of the vendor model | `api/utils.rs:628-923` | the plaintext verifier; consensus for plain proofs and for the noise product the STARK takes as known values |
| `(sign, q, E)` decode and product rounding | `circuit/luts/tensix.rs:39-116` | generates TensixAlign and feeds the AIR witness (one source for both) |
| Lane sum, three-term add, normalise, round | `circuit/matmul_tensix/stark.rs:139, 239` (`lane_witness`, `step_witness`) | AIR witness |
| Test ports | `luts/tensix/tests.rs` `mod replay`; `matmul_tensix/review_tests.rs`; Python `tensix/tensix_replay.py` behind `zk-pow/tests/tensix/{model_vectors,policy_fixture}.txt` | references |

The product rounding rule therefore exists three times in shipped code (api, LUT row function, and
implicitly the AIR constraints) and the step rounding twice. Single source of truth: the PIP
pseudocode; in code, `api/utils.rs` is what a plain verifier runs. Agreement is tested:
`tensix_align_matches_the_replay_exhaustively` (LUT against the bit-field form, all 2^16 pairs and
36 shifts), `tensix_air_matches_the_plaintext_replay_and_census_on_{the_policy_fixture,code_tiles}`
(AIR witness against the api replay, words, grids and skip counts), `steps_and_cells_match_model_vectors`
and `policy_matches_python_port` (api against the Python model). A maintainer may still ask the api
replay to call `TensixProduct` so that the decode exists once; the independent ports are what make
the differential tests meaningful, so I would keep them and say so in the module docs.

## Verified as fine

- Rebuilt cache at HEAD is byte-identical to the baseline; H100 and B200 gate counts unchanged.
- Every (b) refactor in section 1, by reading old and new side by side.
- No `unimplemented!`, `todo!` or reachable `unreachable!` in non-test code; no path builds a setup
  during verification; the node rejects byte 4 with an error string, not a panic.
- Test hooks are absent from non-test builds and cannot be enabled by a feature.
- The Rust Tensix replay and census equal the PIP text on 255,440 generated cases and by reading.
- No comment cites an issue or PR number.

## Not checked

- I did not run the full test suite, the Go tests, or the Python tests; I relied on the
  integration logs (`/tmp/tensix-integ/final2_{default,embedded}.log`, 556 and 557 passed) for those
  and ran only the cache build, the budget test and my own differential.
- The two ignored wrapped-proof tests were not run, so "a wrapped Tensix proof fails under the H100
  setup" rests on the STARK-level test and on reading `wrapper.rs:294`.
- Whether an external pool actually calls `verify_plain_proof_v4_ffi` (no caller is in this tree).
- Whether the strip rewrite can produce 0x7F/0xFF (section 4, item 5).
- Why upstream excludes H100 from the Scale public-input tamper (`driver.rs:1760`).
- The AIR's constraints, CTL binding and LUT soundness (earlier reviews), starky, and the
  unchanged tables.
- The differential used k up to 96; long cells (k = 65536) were covered only by the argument on
  ranges, not by execution.
