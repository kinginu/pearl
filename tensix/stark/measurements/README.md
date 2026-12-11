# Wrapped proving: H100 vs B200 vs Tensix (CPU prover)

Branch `tensix/verify` at `eb33a7b7`, release build. Measured 2026-12-08 between 20:42 and 21:00 UTC. No Tenstorrent hardware
was used. All three "devices" are the CPU prover proving that device's statement shape.

## Host

- CPU: AMD Ryzen 7 9700X, 8 cores / 16 threads, 1 socket, boost enabled (max 5.58 GHz)
- Memory: 249 GB total, about 194 GB available at the start
- Background load: two pool-miner Python processes from another user were running throughout (about 1.25 cores
  each, about 2.5 cores total). They were left alone. Load average was 2.35 before the first session; the readings
  before later sessions (about 10) also include the decaying load of the previous benchmark session.

## Threads

`RAYON_NUM_THREADS=8` for proving. The test measures verification on a separate 1-thread rayon pool.

## Commands

From `zk-pow/` in the worktree, with `CARGO_TARGET_DIR` pointing at the release target directory:

```
# Measurement 1: one session; run six times in the order h100, b200, tensix, tensix, b200, h100
RAYON_NUM_THREADS=8 V4_BENCH_REPETITIONS=5 V4_BENCH_DEVICE=<device> \
  /usr/bin/time -v cargo test --release --lib bench_v4_prove -- --ignored --nocapture --test-threads=1

# Measurement 2: the larger fixture, one warm-up plus one timed proof, tensix then h100
RAYON_NUM_THREADS=8 V4_BENCH_REPETITIONS=1 V4_BENCH_SIZE=medium V4_BENCH_DEVICE=<device> \
  /usr/bin/time -v cargo test --release --lib bench_v4_prove -- --ignored --nocapture --test-threads=1
```

`bench_v4_prove` (in `zk-pow/src/v4/api/zk/tests/proof_pipeline_tests.rs`) runs `Fp8Prover::setup` once. It then
runs one warm-up proof and N timed proofs (`Fp8Prover::prove`: batch STARK plus recursive wrapping, giving the
compact proof bytes). After each proof it runs an untimed multi-threaded verification. After the last proof it takes
the median of 9 single-thread `verify_block` runs. The job is `fixture_job()`, a 16x16 dense tile at k = 2048 (m = n = 32),
or `fixture_job_medium()` (16x16 at k = 4096) when `V4_BENCH_SIZE=medium`. Before proving, the test sets
`plain.job.common.device` to the chosen device.

## Measurement 1: fixture_job (16x16, k = 2048), 1 warm-up + 5 timed per session, 2 sessions per device

Pooled over the 10 timed proofs per device:

| Device | Proving median (s) | min-max (s) | mean (s) | 1-thread verify median (ms), session a / b | Compact proof (bytes) | Peak RSS (GB), session a / b |
|---|---|---|---|---|---|---|
| H100   | 23.423 | 23.035-26.056 | 23.747 | 25.10 / 24.46 | 61182 | 12.14 / 12.06 |
| B200   | 23.699 | 22.606-26.170 | 23.916 | 24.97 / 24.16 | 61182 | 12.40 / 11.82 |
| Tensix | 23.316 | 22.391-23.946 | 23.280 | 28.72 / 29.47 | 61182 | 12.29 / 12.31 |

Peak RSS is `/usr/bin/time -v` "Maximum resident set size" for the whole test process. It includes setup.

### Raw per-session numbers

| Session | Device | Load avg before (1/5/15 min) | Timed proofs 1-5 (s) | Session median (s) | 1-thread verify (ms) | Peak RSS (kB) | Wall time |
|---|---|---|---|---|---|---|---|
| 1 | H100   | 2.35 5.15 8.73   | 23.393 23.425 23.035 23.529 26.056 | 23.425 | 25.10 | 12144880 | 2:29.22 |
| 2 | B200   | 9.95 7.39 9.04   | 22.606 23.232 23.253 24.849 23.452 | 23.253 | 24.97 | 12403580 | 2:26.54 |
| 3 | Tensix | 10.38 8.56 9.25  | 23.653 23.887 23.706 22.474 22.391 | 23.653 | 28.72 | 12292728 | 2:25.59 |
| 4 | Tensix | 10.41 9.32 9.44  | 23.209 23.424 22.975 23.132 23.946 | 23.209 | 29.47 | 12308528 | 2:26.27 |
| 5 | B200   | 9.95 9.59 9.53   | 24.365 23.731 23.667 23.831 26.170 | 23.831 | 24.16 | 11816796 | 2:31.00 |
| 6 | H100   | 10.92 10.08 9.72 | 23.421 23.444 23.219 24.545 23.406 | 23.421 | 24.46 | 12057576 | 2:27.03 |

Warm-up proofs (not counted): 23.329, 22.810, 22.919, 22.869, 22.644 and 22.493 s for sessions 1-6.

## Measurement 2: larger tile

No existing entry point builds a full Tensix batch proof at a geometry you choose:

- `bench_v4_prove` accepts only `V4_BENCH_SIZE=small|medium`.
- `bench_pipeline` and `bench_layer1_sweep` take larger geometries (up to 128 x 33280), but `Device::H100` is fixed in
  their code.
- `tensix_fuzz_accepted_jobs_prove_large` proves twelve fixed fixture cases; you cannot choose a geometry.
- `standalone_proof_measurement` (`TENSIX_PROVE_SHAPE=h,w,k`) proves the matmul table alone. It does not build a batch
  proof, so it was not run.

The largest geometry that can be selected is therefore `V4_BENCH_SIZE=medium`: a 16x16 tile at k = 4096. Per its doc
comment, InputQuant has 2^16 rows and Blake3 and Matmul have 2^15. The test does not print table heights.

| Device | Load avg before | Warm-up (s) | Timed proof (s) | 1-thread verify median (ms) | Compact proof (bytes) | Peak RSS (kB) |
|---|---|---|---|---|---|---|
| Tensix | 8.87 10.09 9.83 | 22.838 | 23.774 | 39.89 | 61182 | 11604512 |
| H100   | 9.32 10.04 9.83 | 22.921 | 23.935 | 31.13 | 61182 | 11575176 |

## What this shows and what it does not

It shows:

- For this fixture on this CPU with 8 rayon threads, the full wrapped proving time is the same for all three device
  statements within noise. The medians are within 0.4 s (about 1.6 %) of each other, smaller than the spread inside
  each device (up to 3.5 s, from occasional slow repetitions under the background miner load).
- All three produce compact proofs of exactly 61182 bytes. Peak RSS is about 12 GB in each case.
- Doubling k (2048 to 4096) left proving time and proof size unchanged. At these sizes the cost is dominated by the
  fixed-shape recursive wrapping, not by the device-specific batch STARK.
- Single-thread verification is consistently slower for Tensix: about 29 ms against about 24-25 ms at k = 2048, and
  about 40 ms against 31 ms at k = 4096 (one session each, so treat the k = 4096 numbers as indicative).

It does not show:

- Anything about real Tenstorrent, H100 or B200 hardware. Only the CPU prover was timed.
- How the device-specific batch STARK (for example the Tensix matmul table) scales at large tiles. The wrapper hides
  it at these sizes, and no existing entry point proves a large Tensix batch.
- Results on an idle host. Two background miner processes used about 2.5 of 16 hardware threads throughout. The
  device order was interleaved to spread their effect across devices, but it was not removed.
- Statistically significant differences in proving time between the devices. Ten samples per device do not separate
  them.

## Files

- `m1-s<N>-<device>.log`: measurement 1, session N, the full test output plus `/usr/bin/time -v`
- `m2-medium-<device>.log`: measurement 2

Home paths in the logs were replaced with `<worktree>`, `$CARGO_TARGET_DIR` and `~`.
