"""Generates policy_fixture.txt: Tensix jackpot-policy cases computed by the Python policy port.

The Rust test `v4::api::tensix_tests::policy_matches_python_port` replays every case and must agree
exactly. Inputs of `gen` cases come from the integer generator below, which the Rust test mirrors;
`explicit` cases carry their inputs (floating-point operand families of the calibration).

Usage: PYTHONDONTWRITEBYTECODE=1 python gen_policy_fixture.py <dir holding tensix_policy.py> [output file]
"""
import base64
import hashlib
import os
import sys

import numpy as np

PIP_DIR = sys.argv[1]
OUT = sys.argv[2] if len(sys.argv) > 2 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "policy_fixture.txt")
sys.path.insert(0, PIP_DIR)
import calibrate_tensix as ct  # noqa: E402
import tensix_policy as tp  # noqa: E402
from tensix_policy import g  # noqa: E402

PARAMS = tp.tensix(0, "0.105", W=10, window="lane_anchor")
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
    """Integer-only operand families; one draw per code (row-major), then one per block scale if used."""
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


def key(seed):
    rng = SplitMix64(seed)
    return b"".join(rng.next().to_bytes(8, "little") for _ in range(4))


def sha(*parts):
    h = hashlib.sha256()
    for p in parts:
        h.update(p)
    return h.hexdigest()


def le16(a):
    return np.asarray(a).astype("<u2").tobytes()


def le32(a):
    return np.asarray(a).astype("<u4").tobytes()


def hex16(xs):
    return ",".join(f"{int(x):04x}" for x in xs)


def emit(out, head, A, SA, B, SB, key_a, key_b, k):
    h, w = A.shape[0], B.shape[0]
    noise = g.sample_noise(dict(noise_key_a=key_a, noise_key_b=key_b), k, range(h), range(w))
    a = tp.prepare_side(PARAMS, A, SA, noise["e_a"], noise["f_a"], k)
    b = tp.prepare_side(PARAMS, B, SB, noise["e_b"], noise["f_b"], k)
    pol = tp.policy(PARAMS, a, b, k)
    grids, win = tp.tensix_grids(pol["census"]["replay"], PARAMS.window, PARAMS.W)
    assert win == 8 and grids.shape == (h, w, k // 8)
    acc = np.asarray(pol["acc"], np.int64)
    out.append(head)
    out.append(f"key_a {key_a.hex()}")
    out.append(f"key_b {key_b.hex()}")
    out.append("inputs_sha " + sha(A.tobytes(), le16(SA), B.tobytes(), le16(SB), noise["e_a"].tobytes(),
                                   noise["f_a"].tobytes(), noise["e_b"].tobytes(), noise["f_b"].tobytes()))
    for tag, side in (("a", a), ("b", b)):
        out.append(f"{tag}_alpha {hex16(side['alpha'])}")
        out.append(f"{tag}_beta {hex16(side['beta'])}")
        out.append(f"{tag}_l2 {hex16(side['l2'])}")
        out.append(f"{tag}_prime_sha {sha(side['a_prime'].tobytes())}")
        out.append(f"{tag}_prime_head {side['a_prime'].tobytes()[:32].hex()}")
    out.append(f"passed {int(pol['passed'])}")
    out.append(f"first_fail {pol['first_fail']}")
    out.append("report " + pol["report"].replace("\n", "|"))
    out.append(f"skippable {pol['skippable']}")
    out.append(f"budget {pol['budget']}")
    out.append(f"tile_sha {sha(le32(acc))}")
    out.append("tile_head " + ",".join(f"{int(x):08x}" for x in acc.reshape(-1)[:16]))
    out.append(f"grid_sha {sha(le16(grids))}")
    out.append("grid_head " + ",".join(str(int(x)) for x in grids.reshape(-1)[:64]))
    out.append("fold " + g.fold(acc)[1].hex())
    out.append("end")
    return pol


def main():
    out = ["# Generated by gen_policy_fixture.py; do not edit."]
    summary = {}
    n = 0
    shapes = ((16, 16), (4, 64), (64, 4), (8, 32))
    pairs = [("tri", "tri"), ("uniform", "uniform"), ("zero", "zero"), ("sparse75", "sparse75"),
             ("scalespread", "scalespread"), ("blockheavy", "blockheavy"), ("lanespike", "lanespike"),
             ("anchor", "anchor"), ("flat", "tri"), ("tri", "flat"), ("tri", "spike"), ("spike", "tri"),
             ("uniform", "blockheavy"), ("anchor", "sparse75"), ("zero", "tri"), ("scalespread", "uniform"),
             ("flatspike", "tri"), ("tri", "flatspike")]
    for k in (1024, 4096):
        for idx, (fa, fb) in enumerate(pairs):
            for rep in range(2):
                h, w = shapes[(idx + rep + (k == 4096)) % len(shapes)]
                seed_a, seed_b = 0x7E0000 + 4 * n, 0x7E0000 + 4 * n + 1
                key_a, key_b = key(0x7E0000 + 4 * n + 2), key(0x7E0000 + 4 * n + 3)
                A, SA = gen_side(fa, seed_a, h, k)
                B, SB = gen_side(fb, seed_b, w, k)
                head = f"case gen{n:02d} gen k={k} h={h} w={w} fam_a={fa} fam_b={fb} seed_a={seed_a} seed_b={seed_b}"
                pol = emit(out, head, A, SA, B, SB, key_a, key_b, k)
                summary[pol["first_fail"]] = summary.get(pol["first_fail"], 0) + 1
                print(head, "->", pol["first_fail"], pol["skippable"], pol["budget"], flush=True)
                n += 1
    k = 1024
    for idx, fam in enumerate(("t3", "t2", "lognormal", "anchor8", "anchor24", "tri")):
        rng = np.random.default_rng([idx, 0x7E])
        h, w = (16, 16) if idx % 2 == 0 else (4, 16)
        A, SA = ct.family(fam, rng, h, k)
        B, SB = ct.family(fam, rng, w, k)
        key_a, key_b = rng.bytes(32), rng.bytes(32)
        b64 = lambda x: base64.b64encode(x).decode()
        head = (f"case exp{idx:02d} explicit k={k} h={h} w={w} fam_a={fam} fam_b={fam} "
                f"a_ints={b64(A.tobytes())} a_scales={b64(le16(SA))} b_ints={b64(B.tobytes())} b_scales={b64(le16(SB))}")
        pol = emit(out, head, A, SA, B, SB, key_a, key_b, k)
        summary[pol["first_fail"]] = summary.get(pol["first_fail"], 0) + 1
        print(f"exp{idx:02d} {fam} ->", pol["first_fail"], pol["skippable"], pol["budget"], flush=True)
        n += 1
    with open(OUT, "w") as f:
        f.write("\n".join(out) + "\n")
    print(n, "cases", summary)


main()
