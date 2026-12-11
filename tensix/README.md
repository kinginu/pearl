# Tenstorrent Tensix device for Pearl V4: proposal material

This branch (`tensix-pip`) holds a draft Pearl Improvement Proposal that adds the Tenstorrent Blackhole Tensix FPU as a third `Device` (`TENSIX = 4`) of the V4 FP protocol ([PIP-3](https://github.com/pearl-research-labs/pips/blob/main/PIPS/pip-0003.md)), together with its implementation, a machine-checked soundness proof of its matmul AIR, and the evidence behind the arithmetic model.

Status: **draft, not submitted.** Nothing here has been proposed to the Pearl maintainers yet: no PIP has been filed in `pearl-research-labs/pips` and no pull request has been opened against `pearl-research-labs/pearl`.

## Branches

| Branch | Contents |
| --- | --- |
| `tensix-device` | The implementation only, on top of upstream `fp8-scheme` at `43a6e5f5`: the Tensix device in the plaintext verifier and in the STARK (lookup tables, matmul AIR, batch driver, cross-table lookups, recursive wrapper), Go and Python device values. Tensix is **not enabled**: `Device::ALL` is still `[H100, B200]`, the pinned verifier cache is unchanged, and a device-4 certificate is rejected. Its diff against `43a6e5f5` is `stark/patches/tensix-device.diff`. |
| `tensix-pip` (this branch) | `tensix-device`, plus the test-only Rust module that extracts the AIR for the Lean proof (three commits under `zk-pow/src/v4/circuit/matmul_tensix/formal_extract*`), plus this `tensix/` directory. |

The demonstration that enables Tensix (adds it to `Device::ALL` and to the pinned verifier cache) is not published as a branch. It is `stark/patches/tensix-enable.diff`, applied on top of `tensix-device`; see `stark/TENSIX-ENABLEMENT.md`.

## How the pieces relate

```
pip-9999.md (specification: DECODE, STEP, CELL, census, constants)
      ^
      |  formal/: Lean 4 proof that every trace satisfying the AIR's constraints and lookups
      |           exports the specification's CELL word and at least its census count
      v
zk-pow/src/v4/circuit/matmul_tensix/ (STARK circuit; constraints extracted from the Rust code)
```

- [`pip-9999.md`](pip-9999.md): the PIP draft ("Tenstorrent Tensix Device for FP PoUW Certificates").
- [`STATUS.md`](STATUS.md): what is done, what is not, and the evidence table (verified, measured, assumed).
- [`stark/`](stark/): design (`DESIGN.md`), soundness argument (`SOUNDNESS.md`), enablement notes (`TENSIX-ENABLEMENT.md`), four adversarial reviews (`reviews/`), timing measurements (`measurements/`), the patches (`patches/`), and the earlier AIR skeleton the first two reviews examined (`matmul_tensix/`).
- [`formal/`](formal/): the Lean 4 project, its generators, the extracted AIR and the recorded results. Its README states the theorem, the trust chain and what is not covered.
- CPU replay of the arithmetic model: [`tensix_replay.py`](tensix_replay.py) and the standalone [`tensix_replay.rs`](tensix_replay.rs), with [`vectors/`](vectors/).
- Jackpot-policy port and calibration of the constants: [`tensix_policy.py`](tensix_policy.py), [`calibrate_tensix.py`](calibrate_tensix.py), [`calibration/`](calibration/). The policy port is built on [`v4/golden_v4.py`](v4/golden_v4.py), a Python model of the upstream V4 plain-proof verifier, and is checked against the verifier outputs saved in `v4/vecs_small/`.
- [`ttsim_check/`](ttsim_check/): the replay against the arithmetic code of Tenstorrent's simulator, compiled standalone.
- [`probe/`](probe/): the single-core tt-metal probe that produced the simulator and silicon outputs in `vectors/device/`.

The four reviews in `stark/reviews/` were done as part of this work. They are not reviews by the Pearl maintainers or by another third party. As `formal/README.md` says, nothing in the Lean development has been reviewed by a human.

## Evidence and its limits

| Comparison | Result | Limit |
| --- | --- | --- |
| Specification pseudocode vs CPU replay | The replay ports the `STEP` pseudocode; Python and Rust replays agree on 131,072 random steps | Same author for both |
| Replay vs ttsim's arithmetic code (`ttsim_check/`) | 231,072 random steps, 64,516 single products, 90 vector cases, 256 tile cells: 0 differences | Not independent: ttsim and the replay follow the same public ISA documentation |
| Replay vs full simulator (ttsim v1.12.0 and v1.12.1) | All 12 device vectors, 2,168,832 cells: 0 mismatches | Simulator, not hardware |
| Replay vs Blackhole silicon | 2,168,832 cells, 0 mismatches (Pearl operands, uniform random bytes at `k` = 32, 1024, 4096, and all 64,516 valid single-product byte pairs) | **One core (`{0,0}`) of chip 0 of one P300c board, firmware bundle 19.15.0.0**, tt-metal `159280f0416`, stock `matmul_block` kernel. No other core, chip, board SKU or firmware version was measured |
| AIR vs specification | Lean theorem `matmul_tensix_sound`, no `sorry`, axioms `propext`, `Classical.choice`, `Quot.sound` only | Trusted: the Lean transcription of the specification, the extractor, starky's lookup argument and FRI (`formal/README.md`, trust chain) |
| H100 and B200 unchanged | Two-device verifier cache rebuilt from `tensix-device` is byte-identical to upstream's (2,624,474 bytes) | |

What is assumed rather than measured:

- The arithmetic does not change with firmware or software versions, or between cores, chips and board SKUs; the same assumption Pearl makes for the NVIDIA profiles.
- The silicon runs relied on the post-reset values of `FIDELITY_BASE`, `GS_LF` and `Bfp8_HF`, which tt-metal never writes. A variant that writes them was checked on the simulator only (`probe/README.md`, follow-up section).
- The proposed policy constants (Hopper's `δ` and `g`, a 10-bit lane window, the exact lane-anchor census) were calibrated on CPU only (`calibration/`).

## What is asked of reviewers

1. Tenstorrent: confirm that the arithmetic model (the `STEP` pseudocode in `pip-9999.md`) matches Blackhole hardware on every core, chip and firmware version.
2. PIP-3 authors: review the device constants and the census, in particular the lane anchor and its thinner check-3 margin (`pip-9999.md`, Open items), and confirm or correct our reading of the strip rewrite.
3. Pearl maintainers: what a device proposal needs in order to be accepted, and review of the implementation on `tensix-device`.

## Reproducing

All commands run from a fresh clone of this branch. Versions used: Python 3.12 with NumPy 2.x, pytest and `blake3`; Rust 1.99.1 (the repository's `rust-toolchain.toml` pins `stable`); elan 4.5.0, Lean 4.36.0 and Mathlib `v4.36.0` (pinned in `formal/lean/`); g++ 13 with C++20; ttsim source at commit `0afa145`; for the probe, tt-metal at `159280f0416`, clang++-20 and the ttsim v1.12.0 and v1.12.1 Blackhole libraries.

```sh
git clone -b tensix-pip https://github.com/kinginu/pearl.git && cd pearl

# CPU replay and policy port (tensix/)
cd tensix
python3 -m pytest -q test_tensix_replay.py          # the x1 cases skip: that integer-operand model is not included
python3 -m pytest -q test_tensix_policy.py          # 103 passed, 10 skipped (calibration/validation.txt)
rustc --edition 2021 --test tensix_replay.rs -o /tmp/tensix_replay_test && /tmp/tensix_replay_test   # 9 tests

# Replay against ttsim's arithmetic code (ttsim_check/README.md)
git clone https://github.com/tenstorrent/ttsim /tmp/ttsim && git -C /tmp/ttsim checkout 0afa145
sh ttsim_check/extract.sh /tmp/ttsim/src/tensix.cpp /tmp/pip_ttsim && python3 ttsim_check/run_check.py /tmp/pip_ttsim/ttsim_mvmul

# Lean proof (formal/README.md, "How to reproduce")
(cd formal/lean && lake exe cache get) && sh formal/tools/check.sh
cd ..

# STARK implementation and the Rust extraction (stark/patches/README.md, formal/README.md)
cd zk-pow
cargo test --release                                # 599 passed, 0 failed, 37 ignored on tensix-device
python3 ../tensix/stark/policy_lane_anchor_grids.py /tmp/tensix_policy_grids.txt
TENSIX_MODEL_VECTORS=../tensix/vectors/model_vectors.txt TENSIX_POLICY_GRIDS=/tmp/tensix_policy_grids.txt \
  cargo test --release --lib matmul_tensix
cargo run --release --no-default-features --bin build_cache /tmp/v4_cache.bin   # blake3 prefix 1e5bcf193a93ca39f5959760205bbf4f, as pinned upstream
```

The silicon and full-simulator comparison needs a Blackhole card or the ttsim library and a tt-metal build; the steps are in [`probe/README.md`](probe/README.md) ("Build and run"), with `TT_METAL_HOME` pointing at the tt-metal build and `SIM` at the ttsim library. The committed inputs and outputs in `vectors/device/` (with `manifest.json`) can be re-compared against the replay without hardware: `python3 probe/compare.py vectors/device/<name> vectors/device/<name>/C_si.bin vectors/device/<name>/C_ttsim.bin`.

## Licence

See [`LICENSE`](LICENSE). The code changes under `zk-pow/`, `node/` and `miner/` fall under the repository's ISC licence (`../LICENSE`).
