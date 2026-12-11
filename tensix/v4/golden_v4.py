"""Independent CPU golden model of the Pearl V4 (FP8) plain-proof ticket.

Follows zk-pow/src/v4/api (pearl fp8-scheme, 43a6e5f5): verify.rs verify_plain_proof and the
pieces it calls. Every rounding is done on exact integers (value = mag * 2^exp); numpy is used
only for integer vectorisation. Hashing uses the `blake3` package.
"""
import math
import struct
from fractions import Fraction

import blake3
import numpy as np

K_RANK = 32
BLOCK = 8
CHUNK = 1024
GROUP = 32
DEVICES = ("H100", "B200")
DEVICE_BYTE = {"H100": 0, "B200": 1}
LG2_DELTA = {"H100": 0, "B200": -1}
WINDOW_WIDTH = {"H100": 14, "B200": 26}  # windowed_group_sum significand widths (utils.rs)
WINDOW_FRAC_BITS = {"H100": 13, "B200": 25}  # Device::fp8_window_bits (public_params.rs)
STRIP_G = {"H100": ("0.105", "0.105"), "B200": ("0.08", "0.1")}  # Device::downscale_g
OK_MSG = "Mining solution verified successfully"


class Reject(Exception):
    """A verifier error: the message mirrors the upstream anyhow message."""


def delta(device):
    return 2.0 ** LG2_DELTA[device]


# ---------------------------------------------------------------- exact rounding

# (precision bits, exponent of the smallest subnormal ulp)
F32 = (24, -149)
BF16 = (8, -133)
E4M3 = (4, -9)


def rne_code(mag, exp, fmt):
    """Round mag*2^exp (mag >= 0 int) to nearest-even in fmt; returns the unsigned code.
    The code ((lsb - emin) << (p-1)) + q is contiguous across the subnormal and carry edges."""
    p, emin = fmt
    mag = int(mag)
    if mag == 0:
        return 0
    top = mag.bit_length() - 1 + exp
    lsb = max(top - (p - 1), emin)
    sh = lsb - exp
    if sh <= 0:
        q = mag << -sh
    else:
        q = mag >> sh
        rem = mag - (q << sh)
        half = 1 << (sh - 1)
        if rem > half or (rem == half and q & 1):
            q += 1
    return ((lsb - emin) << (p - 1)) + q


def to_f32(sign, mag, exp):
    code = rne_code(mag, exp, F32)
    if code >= 0x7F800000:
        raise Reject("f32 overflow")
    return (sign << 31) | code


def to_bf16(sign, mag, exp):
    code = rne_code(mag, exp, BF16)
    if code >= 0x7F80:
        raise Reject("bf16 overflow")
    return (sign << 15) | code


def to_e4m3(sign, mag, exp):
    return (sign << 7) | min(rne_code(mag, exp, E4M3), 0x7E)  # saturate to 448


def f32_parts(bits):
    bits = int(bits)
    s, e, f = bits >> 31, (bits >> 23) & 0xFF, bits & 0x7FFFFF
    if e == 0xFF:
        raise Reject("non-finite f32")
    return (s, f, -149) if e == 0 else (s, f | 0x800000, e - 150)


def bf16_parts(bits):
    bits = int(bits)
    s, e, f = bits >> 15, (bits >> 7) & 0xFF, bits & 0x7F
    if e == 0xFF:
        raise Reject(f"bf16 value {bits:#06x} is not finite (NaN or infinity)")
    return (s, f, -133) if e == 0 else (s, f | 0x80, e - 134)


def e4m3_parts(bits):
    bits = int(bits)
    s, e, f = bits >> 7, (bits >> 3) & 0xF, bits & 7
    assert bits & 0x7F != 0x7F, "E4M3 NaN"
    return (s, f, -9) if e == 0 else (s, f | 8, e - 10)


def frac_parts(x):
    """Exact (sign, mag, exp) of a Fraction whose denominator is a power of two."""
    x = Fraction(x)
    d = x.denominator
    assert d & (d - 1) == 0
    return (1 if x < 0 else 0, abs(x.numerator), -(d.bit_length() - 1))


def rational_to(fmt_fn, x):
    """Round an arbitrary rational to a format via a long quotient with a sticky bit."""
    x = Fraction(x)
    s = 1 if x < 0 else 0
    n, d = abs(x.numerator), x.denominator
    if n == 0:
        return fmt_fn(s, 0, 0)
    sh = 80 + d.bit_length() - n.bit_length() if d.bit_length() > n.bit_length() else 80
    q, r = divmod(n << sh, d)
    return fmt_fn(s, (q << 1) | (r != 0), -sh - 1)


def value(parts):
    s, m, e = parts
    return (-1) ** s * Fraction(m) * Fraction(2) ** e


def mul_parts(a, b):
    return (a[0] ^ b[0], a[1] * b[1], a[2] + b[2])


def add_parts(a, b):
    """Exact sum as a signed int times 2^e."""
    e = min(a[2], b[2])
    v = (-1) ** a[0] * (a[1] << (a[2] - e)) + (-1) ** b[0] * (b[1] << (b[2] - e))
    return (1 if v < 0 else 0, abs(v), e)


def f32_value(bits):
    return value(f32_parts(bits))


def bf16_value(bits):
    return value(bf16_parts(bits))


def e4m3_value(bits):
    return value(e4m3_parts(bits))


# compute.rs ops: decode to f32, op in f32 (RNE), RNE back to bf16
def bf16_mul(a, b):
    p = mul_parts(bf16_parts(a), bf16_parts(b))
    f = to_f32(*p)
    return to_bf16(*f32_parts(f))


def bf16_div(a, b):
    q = rational_to(to_f32, bf16_value(a) / bf16_value(b))
    return to_bf16(*f32_parts(q))


def bf16_fma_single(a, b, c):
    """Fused a*b + c with one rounding to bf16 (compute.rs bf16_fma's contract)."""
    s = add_parts(mul_parts(bf16_parts(a), bf16_parts(b)), bf16_parts(c))
    return to_bf16(*s)


def bf16_max(a, b):
    return a if bf16_value(a) >= bf16_value(b) else b


def f32_mul(a, b):
    return to_f32(*mul_parts(f32_parts(a), f32_parts(b)))


def f32_add(a, b):
    s = add_parts(f32_parts(a), f32_parts(b))
    if s[1] == 0:
        return 0  # RNE x + (-x) is +0; the H100 replay also canonicalises -0
    return to_f32(*s)


def f32_fma(a, b, c):
    """fp32_fma(a, b, c) = a*b + c, one rounding to f32."""
    return to_f32(*add_parts(mul_parts(f32_parts(a), f32_parts(b)), f32_parts(c)))


def f32_of_decimal(text):
    return rational_to(to_f32, Fraction(text))


def e4m3_from_f32(bits):
    return to_e4m3(*f32_parts(bits))


def binade_parts(p):
    s, m, e = p
    return None if m == 0 else m.bit_length() - 1 + e


_vec = lambda fn, nin: np.frompyfunc(fn, nin, 1)
_v_e4m3_from_f32 = _vec(e4m3_from_f32, 1)
_v_f32_add = _vec(f32_add, 2)


def as_u(arr, dtype):
    return np.asarray(arr.astype(np.int64) if arr.dtype == object else arr).astype(dtype)


# ---------------------------------------------------------------- hashing / transcript

def bhash(msg, key=None):
    return blake3.blake3(msg, key=key).digest() if key is not None else blake3.blake3(msg).digest()


def subkey(label, parent=None):
    return bhash(label, parent)


def hash_labelled(msg, label, parent=None):
    return bhash(msg, subkey(label, parent))


def merkle_root(data, key):
    """Keyed chunk-1024 Merkle root: for 1024-byte leaves the pearl-blake3 tree is the BLAKE3 tree."""
    padded = data + bytes((-len(data)) % CHUNK)
    return bhash(padded, key)


def encode_p_b(k, device, n, w):
    return struct.pack("<IHBBIBIH", k, K_RANK, 0, DEVICE_BYTE[device], n, 3, w, 0)


def encode_p_a(m, h):
    return struct.pack("<IBI", m, 3, h)


def transcript(header76, parent108, device, A, B, SA, SB, h, w, t_a, t_b):
    """Keys, plane roots, H_A/H_B, noise seeds, noise-line keys, jackpot key."""
    m, k = A.shape
    n = B.shape[0]
    key_a = hash_labelled(bytes(header76), b"pearl/v4/FP8/key-A")
    key_b = hash_labelled(bytes(parent108), b"pearl/v4/FP8/key-B")
    le = lambda s: np.ascontiguousarray(s, dtype="<u2").tobytes()
    roots = dict(values_a=merkle_root(np.ascontiguousarray(A, np.int8).tobytes(), key_a),
                 scales_a=merkle_root(le(SA), key_a),
                 values_b=merkle_root(np.ascontiguousarray(B, np.int8).tobytes(), key_b),
                 scales_b=merkle_root(le(SB), key_b))
    hash_a = bhash(roots["values_a"] + roots["scales_a"], key_a)
    hash_b = bhash(roots["values_b"] + roots["scales_b"], key_b)
    p_b, p_a = encode_p_b(k, device, n, w), encode_p_a(m, h)
    seed_b = hash_labelled(hash_b + key_b + p_b, b"pearl/v4/FP8/seed-B")
    seed_a = hash_labelled(hash_a + seed_b + key_a + p_a, b"pearl/v4/FP8/seed-A")
    return dict(key_a=key_a, key_b=key_b, roots=roots, hash_a=hash_a, hash_b=hash_b, p_a=p_a, p_b=p_b,
                seed_a=seed_a, seed_b=seed_b,
                noise_key_a=subkey(b"pearl/v4/FP8/noise-line", seed_a),
                noise_key_b=subkey(b"pearl/v4/FP8/noise-line", seed_b),
                jackpot_key=subkey(b"pearl/v4/FP8/jackpot", seed_a),
                public_prefix=bytes(parent108) + p_b + hash_b + p_a + hash_a + struct.pack("<II", t_a, t_b))


# ---------------------------------------------------------------- noise lines (noise.rs)

_NUMER = to_bf16(*frac_parts(8192))  # bf16(NOISE_TARGET_NORM * INT_SQRT_PREC)
_entry_cache = {}


def normalize_line(raw):
    sumsq = sum(((b & 0x7F) + 1) ** 2 for b in raw)
    norm_scaled = math.isqrt(sumsq * 32 * 32)
    denom = to_bf16(0, norm_scaled, 0)  # exact in f32 (< 2^24), so one RNE to bf16
    scale = bf16_div(_NUMER, denom)
    out = bytearray(len(raw))
    for i, b in enumerate(raw):
        key = (scale, b)
        if key not in _entry_cache:
            xb = to_bf16(b >> 7, (b & 0x7F) + 1, 0)
            entry = bf16_mul(xb, scale)
            _entry_cache[key] = to_e4m3(*bf16_parts(entry))
        out[i] = _entry_cache[key]
    return bytes(out)


def sample_line(key, side, factor, index, rank=K_RANK):
    material = bytes([side, factor]) + struct.pack("<I", index) + bytes(58)
    return normalize_line(blake3.blake3(material, key=key).digest(length=rank))


def noise_lines(key, side, factor, indices):
    return np.frombuffer(b"".join(sample_line(key, side, factor, int(i)) for i in indices),
                         np.uint8).reshape(len(indices), K_RANK)


def sample_noise(tr, k, a_rows, b_rows):
    """E_A (seedA, side A), E_B (seedB, side B), F_A / F_B (seedB, sides A / B); F stored k x r."""
    return dict(e_a=noise_lines(tr["noise_key_a"], 0, 0, a_rows),
                e_b=noise_lines(tr["noise_key_b"], 1, 0, b_rows),
                f_a=noise_lines(tr["noise_key_b"], 0, 1, range(k)),
                f_b=noise_lines(tr["noise_key_b"], 1, 1, range(k)))


# ---------------------------------------------------------------- FP8 matmul model (utils.rs)

NONE = -(1 << 30)  # "no binade" sentinel


def bitlen(x):
    """Bit length of a non-negative int64 array below 2^53."""
    return np.frexp(x.astype(np.float64))[1].astype(np.int64)


def e4m3_fields(b):
    b = np.asarray(b).astype(np.int64)
    ef = (b >> 3) & 0xF
    man = b & 7
    return (b >> 7) & 1, np.where(ef != 0, man | 8, man), np.maximum(ef, 1)


def products(a, b):
    """FP8 product GFloats (sign, stored exponent, significand) of broadcast E4M3 byte arrays."""
    sa, ma, qa = e4m3_fields(a)
    sb, mb, qb = e4m3_fields(b)
    sig = (ma * mb) << 17
    return sa ^ sb, qa + qb - 14, sig


def product_binades(a, b):
    _, ma, qa = e4m3_fields(a)
    _, mb, qb = e4m3_fields(b)
    pm_ = ma * mb
    return np.where(pm_ != 0, qa + qb - 20 + bitlen(pm_) - 1, NONE)


def gfloat_from_f32(bits):
    bits = np.asarray(bits).astype(np.int64)
    ef = (bits >> 23) & 0xFF
    frac = bits & 0x7FFFFF
    sig = np.where(ef != 0, frac | 0x800000, frac)
    exp = np.where(ef != 0, ef - 127, -126)
    return (bits >> 31) & 1, exp, sig


def f32_binade(bits):
    _, exp, sig = gfloat_from_f32(bits)
    return np.where(sig != 0, exp + bitlen(sig) - 24, NONE)


def group_sum(sign, exp, sig, width, info=False):
    """windowed_group_sum over the last axis: anchor at the max stored exponent, truncate
    every term toward zero to the window, add exactly, truncate the sum to `width` bits."""
    nz = sig != 0
    any_nz = nz.any(-1)
    maxe = np.where(nz, exp, NONE).max(-1)
    shift = maxe[..., None] - exp
    diff = width - 24
    shifted = sig << diff if diff >= 0 else sig >> -diff
    live = nz & (shift < 32)
    aligned = np.where(live, shifted >> np.clip(shift, 0, 63), 0)
    acc = np.where(sign != 0, -aligned, aligned).sum(-1)
    neg = (acc < 0).astype(np.int64)
    mag = np.abs(acc)
    assert (mag < (1 << 32)).all(), "group sum exceeds the u32 significand"
    wid = bitlen(mag)
    e = maxe + wid - width
    s = np.where(wid > width, mag >> np.clip(wid - width, 0, 63), mag << np.clip(width - wid, 0, 63))
    under = e < -126
    ush = np.clip(-126 - e, 0, 63)
    s = np.where(under, np.where(ush >= 32, 0, s >> ush), s)
    e = np.where(under, -126, e)
    s = s << -diff if diff < 0 else s >> diff
    biased = e + 127 - ((s & 0x800000) == 0)
    assert ((biased < 255) | (s == 0)).all(), "group sum overflows f32"
    bits = (neg << 31) | ((biased & 0xFF) << 23) | (s & 0x7FFFFF)
    bits = np.where(s == 0, neg << 31, bits)
    bits = np.where(any_nz, bits, 0)
    if not info:
        return bits
    return bits, dict(maxe=maxe, shift=shift, nz=nz, live=live, shifted=shifted, aligned=aligned, acc=acc)


def matmul_b200(a, b, acc=None):
    """B200 tile replay: groups of 32 products plus the f32 carry, ascending. Returns
    (partials per group [g, h, w] f32 bits, renormalised output)."""
    h, k = a.shape
    w = b.shape[0]
    carry = np.zeros((h, w), np.int64) if acc is None else np.asarray(acc, np.int64).reshape(h, w)
    partials = []
    for g0 in range(0, k, GROUP):
        ps, pe, psig = products(a[:, None, g0:g0 + GROUP], b[None, :, g0:g0 + GROUP])
        cs, ce, csig = gfloat_from_f32(carry)
        carry = group_sum(np.concatenate([cs[..., None], ps], -1), np.concatenate([ce[..., None], pe], -1),
                          np.concatenate([csig[..., None], psig], -1), WINDOW_WIDTH["B200"])
        partials.append(carry)
    if k % GROUP:
        return np.stack(partials), carry  # a trailing short group is itself the final sum
    # whole groups: the final singleton re-sum (identity except -0 -> +0)
    cs, ce, csig = gfloat_from_f32(carry)
    out = group_sum(cs[..., None], ce[..., None], csig[..., None], WINDOW_WIDTH["B200"])
    return np.stack(partials), out


def matmul_h100(a, b, policy=False):
    """H100 replay: 128-product windows from +0, chained rank-32 atoms (width 14), then one
    f32 RNE add into the running total. With policy, also the window Z and cell M binades."""
    h, k = a.shape
    w = b.shape[0]
    assert k % GROUP == 0
    total = np.zeros((h, w), np.int64)
    m_cell = np.full((h, w), NONE, np.int64)
    z_windows = []
    for ws in range(0, k, 128):
        local = np.zeros((h, w), np.int64)
        z = np.full((h, w), NONE, np.int64)
        for at in range(ws, min(ws + 128, k), GROUP):
            ab, bb = a[:, None, at:at + GROUP], b[None, :, at:at + GROUP]
            ps, pe, psig = products(ab, bb)
            if policy:
                pb = product_binades(ab, bb).max(-1)
                z = np.maximum(z, pb)
                m_cell = np.maximum(m_cell, pb)
            cs, ce, csig = gfloat_from_f32(local)
            local = group_sum(np.concatenate([cs[..., None], ps], -1), np.concatenate([ce[..., None], pe], -1),
                              np.concatenate([csig[..., None], psig], -1), WINDOW_WIDTH["H100"])
            if policy:
                z = np.maximum(z, f32_binade(local))
                m_cell = np.maximum(m_cell, exact_sum_binade(total, local))
        z_windows.append(z)
        total = as_u(_v_f32_add(total.astype(object), local.astype(object)), np.int64)
    return total, (np.stack(z_windows, -1) if policy else None), m_cell


def _exact_sum_binade(x, y):
    b = binade_parts(add_parts(f32_parts(x), f32_parts(y)))
    return NONE if b is None else b


_v_exact_sum_binade = _vec(_exact_sum_binade, 2)


def exact_sum_binade(x, y):
    return as_u(_v_exact_sum_binade(x.astype(object), y.astype(object)), np.int64)


def noise_matmul(device, e, f):
    """N = E @ F^T for the rank-32 noise: one atom from +0, -0 canonicalised to +0."""
    out = []
    for c0 in range(0, f.shape[0], 2048):  # column chunks bound the temporaries
        ps, pe, psig = products(e[:, None, :], f[None, c0:c0 + 2048, :])
        out.append(group_sum(ps, pe, psig, WINDOW_WIDTH[device]))
    bits = np.concatenate(out, 1)
    return np.where(bits == 0x80000000, 0, bits)


# ---------------------------------------------------------------- prequant (prequant.rs)

def open_prequant(ints, scales):
    """Clean BF16 codes: int8 * scale, exact, one RNE to bf16."""
    rows, k = ints.shape
    out = np.zeros((rows, k), np.int64)
    cache = {}
    for i in range(rows):
        for j in range(k):
            key = (int(ints[i, j]), int(scales[i, j // BLOCK]))
            if key not in cache:
                v, sc = key
                s, m, e = bf16_parts(sc)
                p = (s ^ (v < 0), abs(v) * m, e)
                to_f32(*p)  # the f32 product must be finite
                cache[key] = to_bf16(*p)
            out[i, j] = cache[key]
    return out


def sqrt_bf16_rne(num, den):
    """RNE_bf16(sqrt(num/den)) for positive integers, as a bf16 code."""
    q = Fraction(num, den)
    # floor(log2 sqrt(q))
    lg = q.numerator.bit_length() - q.denominator.bit_length()
    if Fraction(2) ** lg > q:
        lg -= 1
    f = max(lg // 2, -126)  # binade of sqrt, clamped to the subnormal binade
    lsb = f - 7
    t2 = q / Fraction(4) ** lsb  # (sqrt(q)/2^lsb)^2
    t = math.isqrt(t2.numerator // t2.denominator)
    mid2 = Fraction((2 * t + 1) ** 2, 4)
    if t2 > mid2 or (t2 == mid2 and t & 1):
        t += 1
    return rne_code(t, lsb, BF16)


def exact_norms(ints, scales, k):
    """Per-row (l2, linf) bf16 codes per exact_norms: l2 = grid4(RNE_bf16(sqrt(S*2^(E_MAX-268-Wl2)/k)))."""
    wl2 = 27 - (k - 1).bit_length()
    out = []
    for i in range(ints.shape[0]):
        blocks = []
        e_max = 0
        linf = Fraction(0)
        for b in range(k // BLOCK):
            code = int(scales[i, b])
            bf16_parts(code)  # finiteness
            blk = [abs(int(v)) for v in ints[i, b * BLOCK:(b + 1) * BLOCK]]
            ef = (code & 0x7FFF) >> 7
            mm = (code & 0x7F) + (0 if ef == 0 else 128)
            de = 2 * max(ef, 1)
            if max(blk) and mm:
                e_max = max(e_max, de)
            linf = max(linf, max(blk) * bf16_value(code & 0x7FFF))
            blocks.append((mm * mm * sum(v * v for v in blk), de))
        linf_code = rational_to(to_bf16, linf) if linf else 0
        s = sum(((p << wl2) >> max(e_max - de, 0)) if max(e_max - de, 0) < 64 else 0 for p, de in blocks)
        if s == 0:
            l2 = 0
        else:
            num, den = s, k
            ex = e_max - 268 - wl2
            num, den = (num << ex, den) if ex >= 0 else (num, den << -ex)
            l2 = (sqrt_bf16_rne(num, den) + 2) & ~3 & 0xFFFF
        if l2 >= 0x7F80:
            raise Reject("l2 snaps into the bf16 infinity code")
        out.append((l2, linf_code))
    return out


# ---------------------------------------------------------------- quantization (quantization.rs)

def scale_constants(device, r=K_RANK):
    d = delta(device) * math.sqrt(r)  # f64, as upstream
    delta_r = to_bf16(*f32_parts(rational_to(to_f32, Fraction(d))))
    dos = to_bf16(*f32_parts(rational_to(to_f32, Fraction(d / 65536.0))))
    return delta_r, dos


MAX_E4M3_BF16 = to_bf16(*frac_parts(448))
NORM_FLOOR_BF16 = to_bf16(*frac_parts(Fraction(1, 1 << 32)))


def derive_row_scales(device, l2, linf, r=K_RANK):
    delta_r, dos = scale_constants(device, r)
    bound = bf16_fma_single(delta_r, l2, linf)
    alpha = bf16_div(MAX_E4M3_BF16, bound)
    beta = bf16_mul(bf16_mul(alpha, l2), dos)
    return alpha, beta


def bf16_to_f32bits(code):
    return int(code) << 16


def _mixed_one(alpha_f32, beta_f32, scale_code, code, noise_bits):
    coef = f32_mul(alpha_f32, bf16_to_f32bits(scale_code))
    sig = f32_mul(coef, to_f32(1 if code < 0 else 0, abs(int(code)), 0))
    return f32_fma(beta_f32, noise_bits, sig)


_v_mixed = _vec(_mixed_one, 5)


def noisy_quantize(device, ints, scales, norms, e, f):
    """A' = Q(alpha*X + beta*E@F) with the strip rewrite (Fp8E4M3Quant::noisy_quantize + downscale)."""
    rows, k = ints.shape
    noise = noise_matmul(device, e, f)  # rows x k f32 bits
    alphas, betas, l2s, srms, mixed = [], [], [], [], []
    for i in range(rows):
        l2 = bf16_max(norms[i][0], NORM_FLOOR_BF16)
        linf = bf16_max(norms[i][1], NORM_FLOOR_BF16)
        alpha, beta = derive_row_scales(device, l2, linf)
        af, bf = bf16_to_f32bits(alpha), bf16_to_f32bits(beta)
        sc = np.repeat(scales[i], BLOCK).astype(object)
        mixed.append(as_u(_v_mixed(af, bf, sc, ints[i].astype(object), noise[i].astype(object)), np.int64))
        alphas.append(alpha), betas.append(beta), l2s.append(l2)
        srms.append(f32_mul(af, bf16_to_f32bits(l2)))
    mixed = np.stack(mixed)
    quant = as_u(_v_e4m3_from_f32(mixed.astype(object)), np.int64)
    g_big, g_small = (f32_of_decimal(x) for x in STRIP_G[device])
    out = quant.copy()
    inside_all = np.zeros_like(quant, bool)
    for i in range(rows):
        x = srms[i]
        if not (f32_value(x) >= 4):
            raise Reject("downscaling requires finite scaled_rms >= 4")
        safe_exp = ((x >> 23) & 0xFF) - 127 - 9 + 7
        g = g_big if f32_value(x) >= 8 else g_small
        gs_magn = e4m3_from_f32(f32_mul(g, x))
        in_strip = (quant[i] & 0x7F) < gs_magn
        coin_idx = np.arange(k) - np.arange(k) % 4
        coin = ((mixed[i, coin_idx] >> 8) & 0x7F) < 112
        inside = in_strip & coin
        rewritten = (quant[i] & 0x80) | (safe_exp << 3) | (quant[i] & 7) | 1
        out[i] = np.where(inside, rewritten, quant[i])
        inside_all[i] = inside
    return dict(noise=noise, mixed=mixed, quant=quant, a_prime=out.astype(np.uint8), inside=inside_all,
                alpha=alphas, beta=betas, l2=l2s, scaled_rms=srms)


# ---------------------------------------------------------------- jackpot policy (jackpot_policy.rs, unpredictability.rs)

def _log_bounds():
    """ceil(2^(15 + i/64)): the smallest n with n^64 >= 2^(960+i)."""
    out = []
    for i in range(64):
        target = 1 << (960 + i)
        lo, hi = 1 << 15, 1 << 16
        while lo < hi:
            mid = (lo + hi) // 2
            if mid ** 64 >= target:
                hi = mid
            else:
                lo = mid + 1
        out.append(lo)
    return np.array(out, np.int64)


LOG_BOUNDS = _log_bounds()
SKIP_C = 64 * (16 + 2 * 508) - 128 * 157


def log2_fixed(n):
    n = np.asarray(n, np.int64)
    wbits = np.maximum(bitlen(n) - 1, 0)
    norm = n << (15 - wbits)
    frac = np.searchsorted(LOG_BOUNDS, norm, side="right") - 1
    return np.where(n == 0, 0, 64 * wbits + frac)


def bf16_e_star_m(code):
    code = np.asarray(code, np.int64)
    ex = (code >> 7) & 0xFF
    assert (ex != 255).all()
    man = code & 0x7F
    return np.where(ex == 0, 1, ex), np.where(ex == 0, man, 128 + man)


def lam(device, alpha, x, l2f):
    """lambda(alpha, x, l2f) per unpredictability.rs; alpha / l2f broadcast against x."""
    ae, am = bf16_e_star_m(alpha)
    assert (am >= 128).all()
    xe, xm = bf16_e_star_m(x)
    prod = am * xm
    wd = bitlen(prod)
    x_norm = np.where(xm == 0, 0, prod << np.clip(16 - wd, 0, 63))
    x_enc = np.where(xm == 0, 0, ae + xe - 1 + wd)
    le, lm = bf16_e_star_m(l2f)
    assert (lm >= 128).all()
    sp = am * lm
    wide = (sp >= 1 << 15).astype(np.int64)
    s_norm = sp << (1 - wide)
    s_enc = ae + le + wide + (14 + LG2_DELTA[device])
    x_norm, x_enc, s_norm, s_enc = np.broadcast_arrays(x_norm, x_enc, s_norm, s_enc)
    dom = (x_enc >= s_enc) & (x_norm != 0)
    gap = np.abs(x_enc - s_enc)
    far = gap >= 16
    near = np.where(far, 0, gap)
    big = np.where(dom, x_norm, s_norm)
    small = np.where(dom, s_norm, x_norm)
    q = ((small * small) >> near) >> near
    sos = big * big + np.where(far, 0, q)
    top = sos >> 17
    return 128 * np.maximum(x_enc, s_enc) - 2624 + log2_fixed(top)


def grid_from_binades(device, z, m):
    zq = np.where(z == NONE, NONE, z - WINDOW_FRAC_BITS[device])
    mq = np.where(m == NONE, NONE, m - 18)
    q = np.maximum(zq, mq)
    out = np.where(q == NONE, 0, q + 157)
    assert ((out > 0) | (q == NONE)).all()
    return out


def gauss_kernel(d):
    wv = 2.0 ** (d / 64.0) - 1.0 if d < 4096 else math.inf
    return math.floor(65536.0 * math.exp(-0.5 * wv))


def gauss_row_constants(device, alpha, l2):
    srms = f32_mul(bf16_to_f32bits(alpha), bf16_to_f32bits(l2))
    sv = f32_value(srms)
    if not (4 <= sv < 256):
        raise Reject("noise coverage requires signal RMS in [4, 256)")
    g_big, g_small = (f32_of_decimal(x) for x in STRIP_G[device])
    g = g_big if sv >= 8 else g_small
    code = float(e4m3_value(e4m3_from_f32(f32_mul(g, srms))))
    noise_rms = delta(device) * float(sv)
    if noise_rms >= 4.0:
        return math.floor(65536.0 * 0.65625 * code / noise_rms), 65536
    cap = math.floor(65536.0 * (0.0431 + 0.2738 * (code - 0.4)))
    return 8192, 8 * cap


def coverage_stats(device, clean, alphas, l2s, k):
    threshold = -(-(k << 32) // 25)
    failing, min_product, products_ = 0, None, []
    for i in range(clean.shape[0]):
        try:
            coef, cap = gauss_row_constants(device, alphas[i], l2s[i])
        except Reject:
            failing += 1
            min_product = 0
            products_.append(None)
            continue
        base = int(lam(device, alphas[i], 0, l2s[i]))
        d = lam(device, alphas[i], clean[i], l2s[i]) - base
        assert (d >= 0).all()
        table = {int(v): min(gauss_kernel(int(v)), cap) for v in np.unique(d)}
        ksum = sum(table[int(v)] for v in d)
        prod = min(coef * ksum, (1 << 64) - 1)
        products_.append(prod)
        min_product = prod if min_product is None else min(min_product, prod)
        failing += prod < threshold
    return failing, (0 if min_product is None else min_product), threshold, products_


def dead_count(device, clean, l2s):
    vals = np.vectorize(lambda c: float(bf16_value(int(c))))(clean) if clean.size else clean
    bound = np.array([8.0 * delta(device) * float(bf16_value(l)) for l in l2s])[:, None]
    return int((np.abs(vals) >= bound).sum())


def census(device, a_side, b_side, k):
    """Check 3: replay A' @ B'^T for the M/Z magnitudes and count skippable summands.
    Returns the tile output used by the lottery fold and the skip count."""
    ap, bp = a_side["a_prime"], b_side["a_prime"]
    h, w = ap.shape[0], bp.shape[0]
    la = lam(device, np.array(a_side["alpha"])[:, None], a_side["clean"], np.array(a_side["l2"])[:, None])
    lb = lam(device, np.array(b_side["alpha"])[:, None], b_side["clean"], np.array(b_side["l2"])[:, None])
    info = {}
    if device == "H100":
        acc, z, m_cell = matmul_h100(ap, bp, policy=True)
        grids = grid_from_binades(device, z, m_cell[..., None])  # (h, w, windows)
        win = 128
        info.update(z_windows=z, m_cell=m_cell)
    else:
        partials, out = matmul_b200(ap, bp)
        acc = partials[-1]  # the policy keeps the last partial (no singleton renormalisation)
        pb = np.full((h, w), NONE, np.int64)
        for g in range(0, k, GROUP):
            pb = np.maximum(pb, product_binades(ap[:, None, g:g + GROUP], bp[None, :, g:g + GROUP]).max(-1))
        mb = np.maximum(pb, f32_binade(partials).max(0))
        grids = grid_from_binades(device, mb, mb)[..., None]
        win = k
        info.update(partials=partials, matmul_out=out, m_binade=mb)
    skippable = 0
    for i in range(h):
        s = la[i][None, :] + lb  # (w, k)
        for wi in range(grids.shape[-1]):
            eg = grids[i, :, wi][:, None]
            seg = s[:, wi * win:(wi + 1) * win]
            skippable += int(((eg != 0) & (seg < 128 * eg + SKIP_C)).sum())
    info.update(grids=grids, lambda_a=la, lambda_b=lb)
    return acc, skippable, info


def budget(k, h, w):
    return k * h * w // 20


def fmt_f64(x):
    return str(int(x)) if float(x).is_integer() else repr(float(x))


def policy(device, a_side, b_side, k):
    """All four checks (jackpot_policy.rs); also renders the diagnose report."""
    h, w = a_side["clean"].shape[0], b_side["clean"].shape[0]
    checks = []
    for label, side in (("liveness (A)", a_side), ("liveness (B)", b_side)):
        dead = dead_count(device, side["clean"], side["l2"])
        limit = 0.015625 * side["clean"].size
        checks.append((label, dead <= limit, f"dead={dead} limit={fmt_f64(limit)}"))
    sig = lambda side: [delta(device) * float(bf16_value(a)) * float(bf16_value(l))
                        for a, l in zip(side["alpha"], side["l2"])]
    sigma_a, sigma_b = sig(a_side), sig(b_side)
    for label, sg, rmin in (("noise floor (A)", sigma_a, 4.0), ("noise floor (B)", sigma_b, 8.0)):
        floor = delta(device) * rmin
        failing = sum(s < floor for s in sg)
        checks.append((label, failing == 0, f"min_sigma={min(sg):.6f} floor={floor:.6f} failing_rows={failing}"))
    acc, skippable, cinfo = census(device, a_side, b_side, k)
    cap = budget(k, h, w)
    checks.append(("unpredictable summands", skippable <= cap, f"skippable={skippable} budget={cap}"))
    cov = {}
    for label, side in (("noise coverage (A)", a_side), ("noise coverage (B)", b_side)):
        failing, minp, thr, prods = coverage_stats(device, side["clean"], side["alpha"], side["l2"], k)
        cov[label] = prods
        checks.append((label, failing == 0, f"min_product={minp} threshold={thr} failing_rows={failing}"))
    first = next((n for n, ok, _ in checks if not ok), "passed")
    report = f"jackpot policy rejected ({first})" + "".join(
        f"\n  {n}: {'pass' if ok else 'fail'} {d}" for n, ok, d in checks)
    # verify's evaluate: checks 1-3 short-circuit to "not admissible"; check 4 raises on a bad row
    passed = all(ok for n, ok, _ in checks[:5])
    if passed:
        for label in ("noise coverage (A)", "noise coverage (B)"):
            if any(p is None for p in cov[label]):
                raise Reject("noise coverage requires signal RMS in [4, 256)")
        passed = all(ok for _, ok, _ in checks[5:])
    return dict(passed=passed, first_fail=first, report=report, checks=checks, acc=acc,
                skippable=skippable, budget=cap, sigma_a=sigma_a, sigma_b=sigma_b, census=cinfo)


# ---------------------------------------------------------------- lottery

def fold(tile_bits):
    """xor_fold_extract over sixteen consecutive chunks of the row-major tile."""
    flat = [int(x) for x in np.asarray(tile_bits).reshape(-1)]
    assert len(flat) % 16 == 0
    sub = len(flat) // 16
    lanes = []
    for j in range(16):
        lane = 0
        for v in flat[j * sub:(j + 1) * sub]:
            lane = (lane * 0x9E3779B1 + v) & 0xFFFFFFFF
            lane = ((lane << 13) | (lane >> 19)) & 0xFFFFFFFF
        lanes.append(lane)
    return lanes, b"".join(struct.pack("<I", x) for x in lanes)


def nbits_to_target(nbits):
    exp, mant = nbits >> 24, nbits & 0xFFFFFF
    if mant == 0 or exp == 0 or mant & 0x800000:
        return 0
    return mant >> (8 * (3 - exp)) if exp <= 3 else mant << (8 * (exp - 3))


def difficulty_bound(nbits, h, w, k):
    adj = h * w * k
    if adj >= 1 << 32:
        adj = (1 << 32) - 1
    return min(nbits_to_target(nbits) * adj, (1 << 256) - 1)


def meets_difficulty(j, nbits, h, w, k):
    return int.from_bytes(j, "little") <= difficulty_bound(nbits, h, w, k)


# ---------------------------------------------------------------- statement checks (layout.rs, public_params.rs)

def parse_axis(indices, tile):
    idx = list(indices)
    if not idx:
        raise Reject("pattern parsing error: Empty indices")
    if any(x >= y for x, y in zip(idx, idx[1:])):
        raise Reject("pattern parsing error: Indices not strictly increasing")
    base = idx[0]
    if tile == 0 or base % tile:
        raise Reject(f"pattern parsing error: offset {base} is not a valid tile base for the committed pattern")
    if len(idx) != tile:
        raise Reject("pattern parsing error: opened indices do not match the tile cardinality")
    if idx[-1] != base + tile - 1:
        raise Reject(f"pattern parsing error: opened indices do not match the committed tile at base {base}")
    return base


def check_lottery_layout(h, w):
    if h < 4:
        raise Reject(f"h must be >= 4 || h={h}")
    if w < 16:
        raise Reject(f"w must be >= 16 || w={w}")
    if h * w > 2048:
        raise Reject(f"h*w must be <= 2048 || h={h} w={w}")
    if h * w < 256:
        raise Reject(f"h*w must be >= 256 || h={h} w={w}")
    if (h * w) % 16:
        raise Reject(f"h*w must be a multiple of 16 || h={h} w={w}")


def check_statement(k, m, n, h, w, t_a, t_b):
    if k % 32:
        raise Reject(f"k must be divisible by 32 || k={k}")
    if not 1024 <= k <= 65536:
        raise Reject(f"k out of range || k={k}")
    check_lottery_layout(h, w)
    if t_a + h > m or t_b + w > n:
        raise Reject("tile does not fit")


# ---------------------------------------------------------------- end to end

def prepare_side(device, ints, scales, e, f, k):
    for sc in scales.reshape(-1):
        bf16_parts(int(sc))
    clean = open_prequant(ints, scales)
    norms = exact_norms(ints, scales, k)
    built = noisy_quantize(device, ints, scales, norms, e, f)
    built.update(clean=clean, norms=norms)
    return built


def run(header76, parent108, device, A, B, SA, SB, nbits=None, tile_a=None, tile_b=None,
        rows_a=None, rows_b=None):
    """Golden plain verification. Returns a dict with ok/msg and every intermediate available.
    A (m,k) / B (n,k) int8, SA / SB (rows, k/8) BF16 bits; rows_* are the opened rows."""
    m, k = A.shape
    n = B.shape[0]
    h, w = tile_a or m, tile_b or n
    rows_a = list(range(m)) if rows_a is None else list(rows_a)
    rows_b = list(range(n)) if rows_b is None else list(rows_b)
    if nbits is None:
        nbits = struct.unpack("<I", bytes(header76)[72:76])[0]
    res = dict(device=device, k=k, h=h, w=w)
    try:
        t_a, t_b = parse_axis(rows_a, h), parse_axis(rows_b, w)
        check_statement(k, m, n, h, w, t_a, t_b)
        ra, rb = np.array(rows_a), np.array(rows_b)
        for sc in (SA[ra], SB[rb]):
            for x in sc.reshape(-1):
                bf16_parts(int(x))
        tr = transcript(header76, parent108, device, A, B, SA, SB, h, w, t_a, t_b)
        res["transcript"] = tr
        noise = sample_noise(tr, k, rows_a, rows_b)
        res["noise"] = noise
        a_side = prepare_side(device, A[ra], SA[ra], noise["e_a"], noise["f_a"], k)
        b_side = prepare_side(device, B[rb], SB[rb], noise["e_b"], noise["f_b"], k)
        res.update(a=a_side, b=b_side)
        pol = policy(device, a_side, b_side, k)
        res["policy"] = pol
        res["diagnose"] = pol["report"]
        if not pol["passed"]:
            raise Reject("The jackpot is not admissible")
        lanes, msg = fold(pol["acc"])
        j = bhash(msg, tr["jackpot_key"])
        res.update(c_tile=pol["acc"], lanes=lanes, message=msg, J=j, J_int=int.from_bytes(j, "little"),
                   bound=difficulty_bound(nbits, h, w, k))
        if not meets_difficulty(j, nbits, h, w, k):
            raise Reject("Jackpot condition not satisfied: hash does not meet difficulty target")
        res.update(ok=True, msg=OK_MSG)
    except Reject as e:
        res.update(ok=False, msg=str(e))
    return res


def run_npz(d, proof=None, nbits=None):
    """Golden on a saved vector (fields of official_v4.save_case); opened rows/tile from the proof."""
    kw = {}
    if proof is not None:
        kw = dict(tile_a=proof.a.tile_size, tile_b=proof.b.tile_size,
                  rows_a=list(proof.values_a.row_indices), rows_b=list(proof.values_b.row_indices))
    return run(bytes(d["header"]), bytes(d["parent_header"]), str(d["device"]), d["A"], d["B"],
               d["scales_a"], d["scales_b"], nbits=int(d["nbits"]) if nbits is None else nbits, **kw)
