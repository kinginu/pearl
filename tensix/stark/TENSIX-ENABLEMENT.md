# Tensix enablement (demonstration branch)

Branch `tensix/enable`, based on `tensix-device`. It is a local demonstration for reviewers and
is not part of the integration branch: it changes a consensus artefact (the pinned verifier
cache). Whether any of it is proposed is the project owner's decision. Its difference from
`tensix-device` is `patches/tensix-enable.diff`.

On `tensix-device` a Tensix statement proves and verifies only against a verifier setup that the
caller builds; the shipped cache has no Tensix entry and a published Tensix proof is rejected
with "no cached fp8 verifier setup". On this branch the cache holds a third setup, and a wrapped
Tensix proof is accepted by the entry point that already accepts H100 and B200 proofs: Go
`zkpow.VerifyCertificate` -> FFI `verify_zk_proof_v4` -> `Fp8VerifierCache::verify_share` on the
cache returned by `embedded_cache::load()` (`verify_block` is the same function with the header's
own target).

## What changes relative to `tensix-device`

Rust (`zk-pow`):

- `Device::ALL` is `[H100, B200, Tensix]`. `Device::IMPLEMENTED` is kept as an alias of it.
  Everything gated on `ALL` follows: `build_cache`, `Fp8VerifierCache::contains_all_devices`,
  `verify_plain_share` (Go and Python plain-share entry points), the Go FFI cache assertion.
- `api/embedded_cache.rs`: the pinned digest is that of the three-device cache.
- `bindings/go/src/v4/mine.rs`: the explicit device check before mining is removed; every
  decodable device now has a setup.
- Tests that depended on the device list:
  - `tensix_tests::device_constants_follow_the_specification`: asserts Tensix is in `ALL`.
  - `tensix_tests::plain_proof_verifies_only_under_the_committed_device` (the relabel loops) and
    `proof_pipeline_tests::tensix_api_roundtrips_and_rejects_tampering`: "other devices" is now
    H100 and B200 explicitly, since `ALL` contains Tensix itself.
  - `tensix_fuzz_tests::run_relabel`: same reason.
  - `cpu_b` tests `noise_dots_are_the_device_atoms` and
    `rows_match_the_verifiers_noisy_quantization`: restricted to H100 and B200, the devices
    with a CPU B-preparation arithmetic.
  - `regenerate_go_fixture`: covers all three devices; `V4_FIXTURE_DEVICE=<suffix>` regenerates
    one file and leaves the others untouched.
  - `embedded_cache_verifies_the_committed_go_fixtures`: loads the Tensix fixture; the relabel
    check now relabels each fixture as each other device and expects rejection (on
    `tensix-device` it expected a cache miss for Tensix).
  - `wrapped_devices_roundtrip_through_embedded_cache` (ignored): three devices, each proof
    rejected under both other setups.
- `matmul_tensix/fuzz_tests.rs` takes its lookup counts from `prove_tests`. This is unrelated to
  enablement and is also on `tensix-device` (`eb33a7b7`), so it is not in `patches/tensix-enable.diff`.

Go (`node/zkpow`):

- `checkMineDevice` accepts `DeviceTensix`.
- `TestVerifyCertificateV4` loads the Tensix fixture; `TestMineV4AndVerify` mines, proves and
  verifies device 4; `TestVerifyCertificateV4RelabelledDevice` replaces the Tensix cache-miss
  test and relabels every fixture as every other device.

Python: `py-pearl-mining/tests/test_fp8_ancestry.py` includes the Tensix fixture and cache entry.
`miner-base` still refuses to submit Tensix proofs (`_native_device`); that is unchanged.

## Consensus artefacts that change

| artefact | `tensix-device` | this branch |
|---|---|---|
| `v4_cache.bin` size | 2,624,474 bytes | 3,936,707 bytes |
| cache digest pin (blake3, first 32 hex) | `1e5bcf193a93ca39f5959760205bbf4f` | `178dc6576ad78edc3d2c7623e1208de5` |
| cache entries | devices 0, 1 | devices 0, 1, 4 |
| `Device::ALL` | H100, B200 | H100, B200, Tensix |
| Go fixtures | `fp8_zk_proof_{h100,b200}.bin` | plus `fp8_zk_proof_tensix.bin` (61,611 bytes) |
| Go acceptance | device 4 rejected by `checkMineDevice` and by the cache | device 4 accepted |

The cache is a bincode list of `(device byte, length, setup bytes)` sorted by device byte, after
an 8-byte entry count. Entries are not interleaved and do not depend on the number of devices.
The H100 and B200 entries of the new cache are byte-identical to those of the old one
(1,312,224 bytes each); the new file is the old file with the count changed from 2 to 3 and the
Tensix entry (1,312,224 bytes) appended. The committed H100 and B200 fixtures are unchanged
and verify against the new cache. The cache rebuilds to the same bytes on repeated runs.

Cache build: 17–22 s wall for three setups with six threads, 3.4 GB peak RSS.
Tensix wrapper: stage 1 130,091 gates (limit 131,072), stage 2 7,537 gates (limit 8,192).

## Measurements

Same job for all three devices (`fixture_job`, 16x16 tile, k = 2048), release build,
`RAYON_NUM_THREADS=6`, `nice 15`, via `bench_v4_prove` (one warm-up, three timed runs), the
devices run one after another. The host was busy with other jobs (load 13–16 on 16 cores), so
the differences between devices are within the noise of the run. A comparison on a quiet host
has not been made.

| device | wrapped proving, median (min–max) | verification, 1 thread | compact proof | peak RSS (setup + proving) | cache entry |
|---|---|---|---|---|---|
| H100 | 32.5 s (30.5–33.3) | 26.2 ms | 61,182 bytes | 11.3 GiB | 1,312,224 bytes |
| B200 | 39.0 s (31.9–39.9) | 31.7 ms | 61,182 bytes | 10.7 GiB | 1,312,224 bytes |
| Tensix | 43.4 s (38.9–46.9) | 42.8 ms | 61,182 bytes | 11.7 GiB | 1,312,224 bytes |

Verification through the embedded cache on the committed fixtures (`bench_v4_verify`, one
thread, median of nine; the H100 fixture is a different job), two runs:
H100 25.7 / 30.0 ms, B200 25.9 / 29.8 ms, Tensix 29.8 / 30.2 ms. Within the noise of this host
the three devices verify in the same time.

The compact proof limit is 62,000 bytes (`MaxZKProofSize`). The proving runs were taken before
`tensix-device` was merged in again; the cache rebuilt after the merge is byte-identical, so the
circuits measured are the ones on this branch.

## Test results on this branch

- `cargo test --release` in `zk-pow`: library 567 passed, 28 ignored; integration tests
  1 + 12 + 18 + 1 passed; no failures.
- `cargo test --release --features embedded_cache`: library 568 passed, 30 ignored; integration
  tests 2 + 12 + 18 + 1 passed; no failures. This includes
  `embedded_cache_verifies_the_committed_go_fixtures` for all three fixtures.
- Ignored wrapped tests, run explicitly with `--features embedded_cache`:
  `wrapped_devices_roundtrip_through_embedded_cache`, `tensix_wrapper_fits_the_recursion_budget`
  and `bench_v4_verify` pass after the merge of `tensix-device`;
  `wrapped_api_roundtrip_and_tamper_rejection` and `tensix_proof_rejects_under_another_device`
  passed before that merge and were not rerun after it.
- Go FFI crate (`zk-pow/bindings/go`, `cargo test --release`): 6 passed.
- `go test -tags zkpow ./node/zkpow/` (Go 1.27.2, FFI library built with
  `cargo build --release` in `zk-pow/bindings/go`): all 26 top-level tests pass, including
  `TestVerifyCertificateV4/tensix`, `TestMineV4AndVerify/tensix` and the six relabel cases.
- Python (`py-pearl-mining` wheel built with maturin from this branch): a Tensix plain proof
  mined by the Rust CPU miner (the binding has no V4 mining function) passes
  `verify_plain_proof_v4`; `Fp8Prover.setup(Device.Tensix).prove` produced a 61,182-byte proof in
  27.8 s after a 6.5 s setup, 8.0 GiB peak RSS; `Fp8Verifier.from_bytes(<cache entry 4>)`
  accepts it (6.8 ms, multi-threaded) and the H100 and B200 entries reject it. The Python test
  suites were not run.

## What a real activation would additionally need

- An activation height (or other fork rule). On this branch device 4 is accepted from genesis
  on every network; nothing gates it by height.
- The final device number. `Tensix = 4` is the working value; it is committed in every
  statement and is the cache key, so changing it changes the fixture and the cache.
- A cache built and pinned by the release process, and Go/Python fixtures regenerated by it.
- Miner support: `miner-base` refuses to submit Tensix proofs, `vllm-miner` has no Tensix tile
  family or CPU B-preparation arithmetic, `pearl-gemm` has no Tensix kernel, and
  `py-pearl-mining` has no V4 mining entry point.
- A decision on the node's CPU miner default (`SolveBlock` uses H100).
- Review of the consensus pins that `tensix-device` added for the Tensix LUT contents, column
  layout and lookup inventory, which the cache digest now also covers.
