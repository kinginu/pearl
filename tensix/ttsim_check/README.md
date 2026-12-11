# Replay against ttsim's arithmetic code

A standalone comparison of the CPU replay (`../tensix_replay.py`) with the matrix-unit arithmetic of Tenstorrent's simulator [ttsim](https://github.com/tenstorrent/ttsim). No device and no tt-metal build are needed.

- `extract.sh` copies four functions verbatim out of ttsim's `src/tensix.cpp` (`fpu_align_term`, `fpu_accum_normalize_encode`, `fpu_exp_prod_adj`, `mvmul`), each from its `static ... name(` line through the first line that is exactly `}`, and builds `harness.cpp` against the copy with g++ (C++20). It prints the line ranges and the sha256 of `tensix.cpp`.
- `harness.cpp` runs ttsim's `mvmul` with FP32 `Dst`, fidelity phase 0 and 8-bit exponent `Src`, one 16-product step per call, reading one cell per line on stdin.
- `run_check.py` feeds the harness random steps (two seeds, 231,072 steps), all 64,516 valid single-product byte pairs, the step and cell cases of `../vectors/model_vectors.json` and the 16 x 16 x 4096 tile, and compares every output word with the replay.

The comparison is not independent of the replay: both follow the same public ISA documentation. The full-simulator and silicon comparisons are in `../probe/`.

## Run

From `tensix/`, with Python 3 and NumPy:

```sh
git clone https://github.com/tenstorrent/ttsim /tmp/ttsim && git -C /tmp/ttsim checkout 0afa145
sh ttsim_check/extract.sh /tmp/ttsim/src/tensix.cpp /tmp/pip_ttsim
python3 ttsim_check/run_check.py /tmp/pip_ttsim/ttsim_mvmul
```

At ttsim commit `0afa145` (`tensix.cpp` sha256 `d1cd8f0c7dab2d6c2c66314ae3b6385d48c9875b142b336e1651f232c0da2dc8`) the output is:

```
random steps seed 0x5ea17e251c5eed00: 131072/131072 identical
random steps seed 0x5ea17e251c5e9a51: 100000/100000 identical
single products: 64516/64516 identical
vector steps and cells: 90/90 identical
tile 16x16 k=4096: 256/256 identical
PASS
```

It takes about 25 s on one core.
