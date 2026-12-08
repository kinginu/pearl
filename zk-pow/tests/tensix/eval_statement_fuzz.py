"""Evaluates random Tensix plain-proof statements with the Python ports, for fuzz_statement_fixture.txt.

Reads the spec lines written by the Rust test `v4::api::tensix_fuzz_tests::emit_statement_fuzz_specs`,
rebuilds both committed matrices with the integer generator of gen_policy_fixture.py and runs the golden
plain verifier (v4/golden_v4.py: transcript, noise, difficulty) with the Tensix policy port
(pip/tensix_policy.py) in place of its policy. The Rust test `statement_verdicts_match_python_port_*`
replays every case.

Usage: PYTHONDONTWRITEBYTECODE=1 python eval_statement_fuzz.py <dir holding tensix_policy.py> <specs> <output>
"""
import hashlib
import multiprocessing
import os
import sys

import numpy as np

PIP_DIR, SPECS, OUT = sys.argv[1], sys.argv[2], sys.argv[3]
sys.path.insert(0, PIP_DIR)
import tensix_policy as tp  # noqa: E402
from tensix_policy import g  # noqa: E402

PARAMS = tp.tensix(0, "0.105", W=10, window="lane_anchor")
DEVICE = PARAMS.register()
g.DEVICE_BYTE[DEVICE] = 4  # Device::Tensix
g.prepare_side = lambda device, ints, scales, e, f, k: tp.prepare_side(PARAMS, ints, scales, e, f, k)
g.policy = lambda device, a, b, k: tp.policy(PARAMS, a, b, k)
MASK = (1 << 64) - 1
UNIT = 0x3F80


class SplitMix64:
    def __init__(self, seed):
        self.s = seed & MASK

    def next(self):
        self.s = (self.s + 0x9E3779B97F4A7C15) & MASK
        z = self.s
        z = ((z ^ (z >> 30)) * 0xBF58476D1CE4E5B9) & MASK
        z = ((z ^ (z >> 27)) * 0x94D049BB133111EB) & MASK
        return z ^ (z >> 31)


def tri(x):
    return (x & 127) + ((x >> 16) & 127) - 127


def pow2(e):
    return (127 + e) << 7


def gen_side(family, seed, rows, k):
    """Copy of gen_side in gen_policy_fixture.py (which runs its generator on import)."""
    rng = SplitMix64(seed)
    n = rows * k
    scales = [UNIT] * (n // 8)
    if family == "zero":
        ints = [0] * n
    elif family == "tri":
        ints = [tri(rng.next()) for _ in range(n)]
    elif family == "uniform":
        ints = [rng.next() % 255 - 127 for _ in range(n)]
    elif family == "sparse75":
        ints = []
        for _ in range(n):
            x = rng.next()
            ints.append(tri(x) if (x >> 40) & 3 == 0 else 0)
    elif family == "flat":
        ints = [96 if rng.next() & 1 else -96 for _ in range(n)]
    elif family == "lanespike":
        ints = [tri(rng.next()) >> 3 for _ in range(n)]
        ints[0::8] = [127] * (n // 8)
    elif family == "scalespread":
        ints = [tri(rng.next()) for _ in range(n)]
        scales = [pow2(rng.next() % 9 - 4) for _ in range(n // 8)]
    elif family == "blockheavy":
        ints = [tri(rng.next()) for _ in range(n)]
        scales = []
        for _ in range(n // 8):
            x = rng.next()
            scales.append(pow2((x >> 8) % 7 - 3) | (x & 0x7F))
    elif family in ("anchor", "spike"):
        body, e = (3, 3) if family == "anchor" else (5, 5)
        ints = [tri(rng.next()) >> body for _ in range(n)]
        for i in range(rows):
            ints[i * k] = 127
            scales[i * (k // 8)] = pow2(e)
    elif family == "flatspike":
        ints = [92 if rng.next() & 1 else -92 for _ in range(n)]
        for i in range(rows):
            for u in range(8):
                ints[i * k + u] //= 4
            ints[i * k] = 127
            scales[i * (k // 8)] = pow2(2)
    else:
        raise ValueError(family)
    return (np.array(ints, np.int8).reshape(rows, k), np.array(scales, np.uint16).reshape(rows, k // 8))


def evaluate(line):
    words = line.split(" ")
    args = dict(w.split("=", 1) for w in words[2:])
    k, m, n, h, w = (int(args[x]) for x in ("k", "m", "n", "h", "w"))
    ta, tb = int(args["ta"]), int(args["tb"])
    A, SA = gen_side(args["fam_a"], int(args["seed_a"]), m, k)
    B, SB = gen_side(args["fam_b"], int(args["seed_b"]), n, k)
    le = lambda s: np.ascontiguousarray(s, dtype="<u2").tobytes()
    tile_sha = hashlib.sha256(A[ta:ta + h].tobytes() + le(SA[ta:ta + h]) + B[tb:tb + w].tobytes()
                              + le(SB[tb:tb + w])).hexdigest()
    res = g.run(bytes.fromhex(args["header"]), bytes.fromhex(args["parent"]), DEVICE, A, B, SA, SB,
                tile_a=h, tile_b=w, rows_a=range(ta, ta + h), rows_b=range(tb, tb + w))
    pol = res.get("policy")
    passed = pol is not None and pol["passed"]
    out = [line,
           f"tile_inputs_sha {tile_sha}",
           f"ok {int(res['ok'])}",
           f"msg {res['msg']}",
           f"first_fail {pol['first_fail'] if pol else '-'}",
           "report " + (pol["report"].replace("\n", "|") if pol else "-"),
           f"skippable {pol['skippable'] if pol else '-'}",
           f"jackpot {res['J'].hex() if passed else '-'}",
           "end"]
    return "\n".join(out)


def main():
    with open(SPECS) as f:
        lines = [l.rstrip("\n") for l in f if l.startswith("case ")]
    workers = int(os.environ.get("EVAL_WORKERS", "4"))
    with multiprocessing.Pool(workers) as pool:
        blocks = pool.map(evaluate, lines, chunksize=1)
    with open(OUT, "w") as f:
        f.write("# Generated by eval_statement_fuzz.py from emit_statement_fuzz_specs; do not edit.\n")
        f.write("\n".join(blocks) + "\n")
    tally = {}
    for b in blocks:
        fields = dict(l.split(" ", 1) for l in b.split("\n")[1:-1])
        key = "accepted" if fields["ok"] == "1" else fields["first_fail"] if fields["first_fail"] != "passed" else "difficulty"
        tally[key] = tally.get(key, 0) + 1
    print(len(blocks), "cases", tally)


if __name__ == "__main__":
    main()
