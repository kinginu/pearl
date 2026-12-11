# Tensix device: implementation patch

`tensix-device.diff` is the implementation of this proposal in the Pearl reference
implementation, as one diff against upstream `pearl-research-labs/pearl`, branch `fp8-scheme`,
commit `43a6e5f5`. It is the squashed state of the local branch `tensix-device` at `eb33a7b7`:
63 files, 17,973 insertions, 110 deletions, about 1.7 MB, no file excluded. `COMMITS.txt` lists
the subject lines of the 36 non-merge commits it squashes, newest first.

`tensix-enable.diff` is not part of the proposal's patch. It is the difference from
`tensix-device` to the local demonstration branch `tensix/enable`, which adds Tensix to
`Device::ALL` and the pinned verifier cache (`../TENSIX-ENABLEMENT.md`): 16 files, 234
insertions, 86 deletions. The binary Go fixture `node/zkpow/testdata/fp8_zk_proof_tensix.bin`
(61,611 bytes) is excluded; the branch regenerates it with `regenerate_go_fixture`
(`V4_FIXTURE_DEVICE=tensix`). It applies on top of `tensix-device.diff`.

## Apply

```sh
git clone https://github.com/pearl-research-labs/pearl.git
cd pearl
git checkout 43a6e5f5
git apply /path/to/tensix/stark/patches/tensix-device.diff
```

The patched tree is identical to the branch tree.

## What it does

- Plaintext verifier: `Device::Tensix = 4` with Hopper's constants and `fp8_window_bits = 10`;
  `MatMul_TENSIX` (`api/utils.rs`) and the lane-anchor census (`api/jackpot_policy.rs`), as in
  `pip-9999.md`.
- Lookup tables `TensixAlign` (36 slots over 2^16 rows) and `TensixShift` (256 rows), committed
  like the existing tables (`circuit/luts/tensix.rs`).
- The matmul AIR (`circuit/matmul_tensix/`): 375 columns, 243 constraints of degree at most 3,
  154 lookups per row, one row per two 16-product steps. It is wired into the batch driver, the
  cross-table lookups, the consistency checks and the two-stage recursive wrapper.
- Go (`node/zkpow`) and Python (`miner/`) device enums know value 4 and reject it with a message.

## What it does not enable

Tensix is not activated. `Device::ALL` is still `[H100, B200]`, so `build_cache` builds no Tensix
setup and the shipped verifier cache is unchanged. A certificate with device byte 4 is rejected
with "no cached fp8 verifier setup"; share-facing plain verification (the pool FFI and the
Python binding) rejects devices outside `Device::ALL`; the node refuses to mine device 4. A
Tensix setup can still be built explicitly (`Fp8Verifier::generate`, `Fp8Prover::setup`), which
the tests use.

## Tests

From `zk-pow/` in the patched tree:

```sh
cargo test --release                              # default features
cargo test --release --features embedded_cache    # also checks the pinned cache and Go fixtures
cargo test --release --lib matmul_tensix          # the Tensix AIR only
```

Two default tests read optional inputs from this proposal's `tensix/` directory:

| Variable | Read by | Produce it with |
| --- | --- | --- |
| `TENSIX_MODEL_VECTORS` | `matmul_tensix::tests::witness_matches_model_vectors` | point it at `tensix/vectors/model_vectors.txt`; without it the test uses the PIP's inline vectors |
| `TENSIX_POLICY_GRIDS` | `matmul_tensix::tests::census_matches_python_policy_port` | `python tensix/stark/policy_lane_anchor_grids.py OUT` (NumPy), then set the variable to `OUT`; without it the test is skipped |

```sh
python ../tensix/stark/policy_lane_anchor_grids.py /tmp/tensix_policy_grids.txt
TENSIX_MODEL_VECTORS=../tensix/vectors/model_vectors.txt \
TENSIX_POLICY_GRIDS=/tmp/tensix_policy_grids.txt \
  cargo test --release --lib matmul_tensix
```

The paths assume `tensix/` sits next to `zk-pow/`; adjust them otherwise. The committed fixtures
under `zk-pow/tests/tensix/` (`model_vectors.txt`, `policy_fixture.txt`,
`fuzz_statement_fixture.txt`) need no variable; their generators `gen_policy_fixture.py` and
`eval_statement_fuzz.py` take the directory holding `tensix_policy.py` as first argument.

Ignored tests (`--ignored`) cover the recursion budget, wrapped proofs, the large randomized
runs and measurements. The measurement and fuzz tests read further variables
(`TENSIX_PROVE_SHAPE`, `TENSIX_PROVE_DEVICE`, `TENSIX_PROVE_FAMILY`, `TENSIX_PROVE_TRACE_ONLY`,
`TENSIX_FUZZ_SPECS`, `TENSIX_FUZZ_CASES`, `TENSIX_RELABEL_BITS`), documented at their use.

Results on the branch are in `../DESIGN.md` §10 and §11.
