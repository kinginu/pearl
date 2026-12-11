"""Accumulation statistics of the V4 FP8 tile matmul on the golden model (golden_v4.py).

Usage: RAYON_NUM_THREADS=4 OMP_NUM_THREADS=4 nice -n 10 python stats_v4.py [--quick]
Writes stats_v4_out.txt next to this file.
"""
import os
import sys
import time
from collections import Counter, defaultdict

import numpy as np

import golden_v4 as g

HERE = os.path.dirname(os.path.abspath(__file__))
H = W = 16
OUT_LINES = []


def out(s=""):
    print(s, flush=True)
    OUT_LINES.append(s)


def triangular(rng, shape):
    """mine.rs distribution: (x & 127) + ((x >> 16) & 127) - 127 over a u32 draw."""
    x = rng.integers(0, 1 << 32, size=shape, dtype=np.uint64)
    return ((x & 127).astype(np.int16) + ((x >> 16) & 127).astype(np.int16) - 127).astype(np.int8)


def build(device, kind, k, seed):
    rng = np.random.default_rng(seed)
    if kind == "triangular":
        A, B = triangular(rng, (H, k)), triangular(rng, (W, k))
    else:
        A, B = np.zeros((H, k), np.int8), np.zeros((W, k), np.int8)
    S = np.full((H, k // 8), 0x3F80, np.uint16)
    header, parent = rng.bytes(76), rng.bytes(108)
    tr = g.transcript(header, parent, device, A, B, S, S, H, W, 0, 0)
    noise = g.sample_noise(tr, k, range(H), range(W))
    a = g.prepare_side(device, A, S, noise["e_a"], noise["f_a"], k)
    b = g.prepare_side(device, B, S, noise["e_b"], noise["f_b"], k)
    return a, b


# ---------------------------------------------------------------- operand statistics

def band(counts, frac):
    """Smallest run of consecutive exponent fields holding >= frac of the nonzero cells."""
    total = counts.sum()
    best = None
    for lo in range(16):
        for hi in range(lo, 16):
            c = counts[lo:hi + 1].sum()
            if c >= frac * total - 1e-9:
                key = (hi - lo, -c)
                if best is None or key < best[0]:
                    best = (key, lo, hi)
                break
    return best[1], best[2]


def operand_stats(name, ops, insides):
    q = np.concatenate([o.reshape(-1) for o in ops]).astype(np.int64)
    ins = np.concatenate([i.reshape(-1) for i in insides])
    field = (q >> 3) & 0xF
    zero = (q & 0x7F) == 0
    nzf = np.bincount(field[~zero], minlength=16)
    out(f"  {name}: cells={q.size} exact zeros={zero.mean():.4%} rewritten by strip={ins.mean():.4%}")
    out("    exponent field: " + " ".join(f"{e}:{nzf[e] / q.size:.4f}" for e in range(16) if nzf[e]))
    mag = np.abs(np.array([float(g.e4m3_value(int(x))) if x != 127 else np.nan for x in range(128)]))[q & 0x7F]
    nzm = mag[~zero]
    hist = Counter(np.floor(np.log2(nzm)).astype(int).tolist())
    out("    |value| binade (log2 floor): " + " ".join(f"{b}:{hist[b] / q.size:.4f}" for b in sorted(hist)))
    out(f"    |value| range: min nonzero {nzm.min():g}  max {nzm.max():g}  median {np.median(nzm):g}")
    bands = {}
    for p in (0.95, 0.99, 1.0):
        lo, hi = band(nzf, p)
        tiny = (~zero & (field < lo)).mean()
        bands[p] = (lo, hi)
        out(f"    {p:.0%} band: fields {lo}..{hi} ({hi - lo + 1} binades); tiny (nonzero below band) "
            f"{tiny:.4%}")
    ns = ~zero & ~ins
    bands["nonstrip99"] = band(np.bincount(field[ns], minlength=16), 0.99)
    out(f"    99% band of non-strip nonzero cells: fields {bands['nonstrip99'][0]}..{bands['nonstrip99'][1]}; "
        f"strip or below it {(ins | (ns & (field < bands['nonstrip99'][0]))).mean():.4%}")
    return bands


# ---------------------------------------------------------------- B200 group analysis

def bucket(gi):
    return "g1" if gi == 0 else "g2-4" if gi < 4 else "g5-32" if gi < 32 else "g33+"


class GroupStats:
    def __init__(self):
        self.c = defaultdict(int)
        self.shift_prod = Counter()
        self.shift_carry = Counter()
        self.loss_terms = Counter()
        self.width_prod = defaultdict(Counter)
        self.width_carry = defaultdict(Counter)
        self.counterexamples = []


def analyse_group(st, device, gi, carry, ab, bb, tinies, strip_a, strip_b):
    """One accumulation group (carry + 32 products) per cell; returns the collapsed carry."""
    width = g.WINDOW_WIDTH[device]
    diff = width - 24
    ps, pe, psig = g.products(ab[:, None, :], bb[None, :, :])
    cs, ce, csig = g.gfloat_from_f32(carry)
    sign = np.concatenate([cs[..., None], ps], -1)
    exp = np.concatenate([ce[..., None], pe], -1)
    sig = np.concatenate([csig[..., None], psig], -1)
    bits, inf = g.group_sum(sign, exp, sig, width, info=True)
    nz, shift, aligned = inf["nz"], inf["shift"], inf["aligned"]
    sh = np.clip(shift, 0, 62)
    pre_loss = (sig & ((1 << -diff) - 1)) != 0 if diff < 0 else np.zeros_like(nz)
    exact = ~nz | ((shift < 32) & ((inf["shifted"] & ((np.int64(1) << sh) - 1)) == 0) & ~pre_loss)
    lost = nz & ~exact
    dropped = nz & (aligned == 0)
    partial = lost & ~dropped
    prod_nz = nz[..., 1:]
    strip_prod = (strip_a[:, None, :] | strip_b[None, :, :]) & prod_nz
    cells = bits.size
    b = bucket(gi)
    c = st.c
    c["groups"] += cells
    c[b + ":groups"] += cells
    c["prod_terms"] += int(prod_nz.sum())
    c["prod_exact"] += int((prod_nz & exact[..., 1:]).sum())
    c["prod_partial"] += int(partial[..., 1:].sum())
    c["prod_dropped"] += int(dropped[..., 1:].sum())
    st.shift_prod.update(shift[..., 1:][prod_nz].tolist())
    carry_nz = nz[..., 0]
    st.shift_carry.update(shift[..., 0][carry_nz].tolist())
    carry_lost = lost[..., 0]
    prod_lost = lost[..., 1:]
    n_prod_lost = prod_lost.sum(-1)
    any_lost = carry_lost | (n_prod_lost > 0)
    # final normalisation: compare the collapsed value with the exact sum of the aligned terms
    rs, rexp, rsig = g.gfloat_from_f32(bits)
    acc = np.abs(inf["acc"])
    d = rexp - (inf["maxe"] - diff)
    lhs = np.where(d >= 0, rsig << np.clip(d, 0, 40), rsig)
    rhs = np.where(d >= 0, acc, acc << np.clip(-d, 0, 40))
    final_lost = (lhs != rhs) & (acc != 0)
    cls_i = ~any_lost
    cls_ii = carry_lost & (n_prod_lost == 0)
    cls_iii = n_prod_lost > 0
    thr_c, thr_p = (3, 20) if diff >= 0 else (1, 8)  # shifts at which carry / product bits can fall out
    pot_carry = carry_nz & (shift[..., 0] >= thr_c)
    pot_prod = (prod_nz & (shift[..., 1:] >= thr_p)).sum(-1)
    for key, val in (("any_lost", any_lost), ("final_lost", final_lost), ("carry_lost", carry_lost),
                     ("cls_i", cls_i), ("cls_ii", cls_ii), ("cls_iii", cls_iii),
                     ("pot_none", ~pot_carry & (pot_prod == 0)), ("pot_carry_only", pot_carry & (pot_prod == 0)),
                     ("pot_prod", pot_prod > 0)):
        n = int(val.sum())
        c[key] += n
        c[b + ":" + key] += n
    st.loss_terms.update(n_prod_lost[cls_iii].tolist())
    c["lost_prod_terms"] += int(prod_lost.sum())
    c["pot_prod_terms"] += int(pot_prod.sum())
    for tn, (tiny_a, tiny_b, _) in list(tinies.items()) + [("strip", (strip_a, strip_b, 0))]:
        tiny_prod = (tiny_a[:, None, :] | tiny_b[None, :, :]) & prod_nz
        c[tn + ":lost_prod_terms_tiny"] += int((prod_lost & tiny_prod).sum())
        c[tn + ":cls_iii_all_tiny"] += int((cls_iii & ~(prod_lost & ~tiny_prod).any(-1)).sum())
        c[tn + ":pot_prod_terms_tiny"] += int((prod_nz & (shift[..., 1:] >= thr_p) & tiny_prod).sum())
    if device == "B200":
        # (2i) on loss-free groups the result must be RZ to 24 bits of the exact carry + product sum
        ok = cls_i & nz.any(-1)
        mine = np.where(nz, exp, 1 << 20).min(-1)
        rel = np.where(nz, exp - mine[..., None], 0)
        safe = (np.where(nz, rel + g.bitlen(sig), 0) <= 56).all(-1)
        c["rz_unchecked"] += int((ok & ~safe).sum())
        ok &= safe
        terms = np.where(nz, sig << np.clip(rel, 0, 56), 0)
        ex = np.where(sign != 0, -terms, terms).sum(-1)
        X = np.abs(ex)
        e0 = mine - 23
        top = g.bitlen(X) - 1 + e0
        lsb = np.maximum(top - 23, -149)
        s2 = lsb - e0
        qv = np.where(s2 >= 0, X >> np.clip(s2, 0, 63), X << np.clip(-s2, 0, 63))
        rz = (((ex < 0).astype(np.int64)) << 31) | (((lsb + 149) << 23) + qv)
        rz = np.where(X == 0, 0, rz)
        bad = ok & (rz != bits)
        c["rz_checked"] += int(ok.sum())
        c["rz_mismatch"] += int(bad.sum())
        if bad.any() and len(st.counterexamples) < 5:
            i, j = np.argwhere(bad)[0]
            st.counterexamples.append((gi, int(i), int(j), hex(int(rz[i, j])), hex(int(bits[i, j]))))
        # (4) the cheap exponent bound E_ub from per-row maxima of the exponent fields
        qa = np.maximum((ab.astype(np.int64) >> 3) & 0xF, 1).max(-1)
        qb = np.maximum((bb.astype(np.int64) >> 3) & 0xF, 1).max(-1)
        e_ub = qa[:, None] + qb[None, :] - 14
        ce_eff = np.where(carry_nz, ce, -(1 << 20))
        ok_carry = ~carry_nz | (ce >= e_ub - 2)
        E = inf["maxe"]
        _, ma, qa_ = g.e4m3_fields(ab)
        _, mb, qb_ = g.e4m3_fields(bb)
        sa = ((ab.astype(np.int64) >> 7) & 1)[:, None, :] ^ ((bb.astype(np.int64) >> 7) & 1)[None, :, :]
        cval = f32_float(carry)
        for tn, (tiny_a, tiny_b, unit_q) in tinies.items():
            nontiny = prod_nz & ~((tiny_a[:, None, :] | tiny_b[None, :, :]))
            ok_prod = (~nontiny | (pe >= np.maximum(e_ub, ce_eff)[..., None] - 19)).all(-1)
            proven = ok_carry & ok_prod
            pot_ok = (~carry_nz | (E - ce <= 2)) & (~nontiny | (E[..., None] - pe <= 19)).all(-1)
            act_ok = ~carry_lost & ~(prod_lost & nontiny).any(-1)
            for key, val in (("ub_proven", proven), ("ub_pot_ok", pot_ok), ("ub_act_ok", act_ok)):
                n = int(val.sum())
                c[tn + ":" + key] += n
                c[tn + ":" + b + ":" + key] += n
            c[tn + ":ub_proven_but_lost"] += int((proven & ~act_ok).sum())
            # (5) exact group sum of non-tiny products in units of the smallest in-band product
            units = (ma[:, None, :] * mb[None, :, :]) << np.clip(qa_[:, None, :] + qb_[None, :, :] - unit_q, 0, 40)
            units = np.where(nontiny, units, 0)
            s_units = np.where(sa != 0, -units, units).sum(-1)
            st.width_prod[tn].update(g.bitlen(np.abs(s_units)).reshape(-1).tolist())
            tot = np.abs(cval * 2.0 ** -(unit_q - 20) + s_units)
            st.width_carry[tn].update(np.where(tot >= 1, np.floor(np.log2(np.maximum(tot, 1))) + 1, 0)
                                      .astype(int).reshape(-1).tolist())
    return bits


def f32_float(bits):
    return np.asarray(bits, np.uint32).view(np.float32).astype(np.float64)


def compare_final(device, ap, bp, final):
    """Final cells vs (a) exact dot rounded RNE to f32 and (b) sequential f32 RNE accumulation."""
    _, ma, qa = g.e4m3_fields(ap)
    _, mb, qb = g.e4m3_fields(bp)
    sa = (ap.astype(np.int64) >> 7) & 1
    sb = (bp.astype(np.int64) >> 7) & 1
    exact = np.zeros(final.shape, np.int64)  # units of 2^-18
    seq = np.zeros(final.shape, np.float32)
    k = ap.shape[1]
    for u in range(k):
        p = (ma[:, None, u] * mb[None, :, u]) << (qa[:, None, u] + qb[None, :, u] - 2)
        p = np.where((sa[:, None, u] ^ sb[None, :, u]) != 0, -p, p)
        exact += p
        seq = (seq + (p.astype(np.float64) * 2.0 ** -18).astype(np.float32)).astype(np.float32)
    rne = np.array([g.to_f32(int(x < 0), abs(int(x)), -18) if x else 0 for x in exact.reshape(-1)],
                   np.int64).reshape(final.shape)
    fin = np.where(final == 0x80000000, 0, final)
    seq_bits = np.where(seq == 0, 0, seq.view(np.uint32).astype(np.int64))
    return (fin != rne).mean(), (fin != seq_bits).mean(), np.abs(f32_float(fin) - exact * 2.0 ** -18).max()


def run_config(device, kind, k, seeds):
    out(f"=== {device}  {kind}  k={k}  tile {H}x{W}  cases={len(seeds)}")
    t0 = time.time()
    sides = [build(device, kind, k, s) for s in seeds]
    tb = time.time() - t0
    bands_a = operand_stats("A'", [a["a_prime"] for a, _ in sides], [a["inside"] for a, _ in sides])
    bands_b = operand_stats("B'", [b["a_prime"] for _, b in sides], [b["inside"] for _, b in sides])
    tdefs = {f"tiny{int(p * 100)}": (bands_a[p][0], bands_b[p][0]) for p in (0.95, 0.99)}
    tdefs["strip+tiny"] = (bands_a["nonstrip99"][0], bands_b["nonstrip99"][0])
    st = GroupStats()
    diffs_rne, diffs_seq, maxerr = [], [], []
    fin_abs, part_abs = [], []
    window_inexact, window_adds = 0, 0
    t1 = time.time()
    for a, b in sides:
        ap, bp = a["a_prime"], b["a_prime"]
        tinies = {tn: (((ap & 0x7F) != 0) & (((ap >> 3) & 0xF) < la), ((bp & 0x7F) != 0) & (((bp >> 3) & 0xF) < lb),
                       max(la, 1) + max(lb, 1)) for tn, (la, lb) in tdefs.items()}
        sta, stb, u = tinies["strip+tiny"]
        tinies["strip+tiny"] = (sta | a["inside"], stb | b["inside"], u)
        sl_t = lambda sl: {tn: (x[:, sl], y[:, sl], u) for tn, (x, y, u) in tinies.items()}
        strip_a, strip_b = a["inside"], b["inside"]
        if device == "B200":
            carry = np.zeros((H, W), np.int64)
            for gi in range(k // 32):
                sl = slice(gi * 32, gi * 32 + 32)
                carry = analyse_group(st, device, gi, carry, ap[:, sl], bp[:, sl], sl_t(sl), strip_a[:, sl],
                                      strip_b[:, sl])
                part_abs.append(np.abs(f32_float(carry)))
            final = carry  # the policy's tile output is the last partial
            ref, _ = g.matmul_b200(ap, bp)
            assert (ref[-1] == final).all()
        else:
            total = np.zeros((H, W), np.int64)
            for ws in range(0, k, 128):
                local = np.zeros((H, W), np.int64)
                for at in range(ws, min(ws + 128, k), 32):
                    sl = slice(at, at + 32)
                    local = analyse_group(st, device, (at - ws) // 32, local, ap[:, sl], bp[:, sl], sl_t(sl),
                                          strip_a[:, sl], strip_b[:, sl])
                    part_abs.append(np.abs(f32_float(local)))
                new = g.as_u(g._v_f32_add(total.astype(object), local.astype(object)), np.int64)
                exact_sum = np.array([g.add_parts(g.f32_parts(int(x)), g.f32_parts(int(y)))
                                      for x, y in zip(total.reshape(-1), local.reshape(-1))], object)
                window_inexact += sum(g.value(e) != g.f32_value(int(n))
                                      for e, n in zip(exact_sum, new.reshape(-1)))
                window_adds += total.size
                total = new
                part_abs.append(np.abs(f32_float(total)))
            final = total
            assert (g.matmul_h100(ap, bp)[0] == final).all()
        r1, r2, me = compare_final(device, ap, bp, final)
        diffs_rne.append(r1), diffs_seq.append(r2), maxerr.append(me)
        fin_abs.append(np.abs(f32_float(final)))
    c = st.c
    G = c["groups"]
    out(f"  groups (cell x group) analysed: {G}")
    P = c["prod_terms"]
    out(f"  product terms nonzero {P}: exact {c['prod_exact'] / P:.4%}  partially truncated "
        f"{c['prod_partial'] / P:.4%}  dropped {c['prod_dropped'] / P:.4%}")
    out(f"  groups with >=1 term losing bits {c['any_lost'] / G:.4%}; final {24 if device == 'B200' else 14}-bit "
        f"truncation discards bits {c['final_lost'] / G:.4%}; carry loses bits in alignment "
        f"{c['carry_lost'] / G:.4%}")
    tot = sum(st.shift_prod.values())
    sp = sorted(st.shift_prod)
    out("  product shift E-e: " + " ".join(f"{s}:{st.shift_prod[s] / tot:.4f}" for s in sp if st.shift_prod[s] / tot >= 1e-4)
        + f"  (max {sp[-1]}; >=20: {sum(v for s, v in st.shift_prod.items() if s >= 20) / tot:.2e})")
    tc = sum(st.shift_carry.values())
    if tc:
        out("  carry shift E-ce: " + " ".join(f"{s}:{st.shift_carry[s] / tc:.4f}" for s in sorted(st.shift_carry)
                                            if st.shift_carry[s] / tc >= 1e-4)
            + f"  (>=3: {sum(v for s, v in st.shift_carry.items() if s >= 3) / tc:.4%})")
    out(f"  group classes (actual bit loss): (i) none {c['cls_i'] / G:.4%}  (ii) carry only {c['cls_ii'] / G:.4%}  "
        f"(iii) some product {c['cls_iii'] / G:.4%}")
    thr = "carry E-ce>=3, product E-e>=20" if device == "B200" else "carry E-ce>=1, product E-e>=8"
    out(f"  group classes (shift thresholds {thr}): none {c['pot_none'] / G:.4%}  "
        f"carry only {c['pot_carry_only'] / G:.4%}  some product {c['pot_prod'] / G:.4%}")
    if c["cls_iii"]:
        out(f"    (iii) losing products per group: {dict(sorted(st.loss_terms.items()))}")
    for tn in [t for t in tdefs if t != "strip+tiny"] + ["strip", "strip+tiny"]:
        what = ("rewritten by the strip rule" if tn == "strip" else
                f"strip-rewritten or below the non-strip 99% band (A<{tdefs[tn][0]}, B<{tdefs[tn][1]})"
                if tn == "strip+tiny" else f"below the {tn[4:]}% band (A<{tdefs[tn][0]}, B<{tdefs[tn][1]})")
        out(f"    operand {what}: losing products involving one {c[tn + ':lost_prod_terms_tiny']}/"
            f"{c['lost_prod_terms']}; (iii) groups whose losers all involve one {c[tn + ':cls_iii_all_tiny']}/"
            f"{c['cls_iii']}; products past the shift threshold involving one {c[tn + ':pot_prod_terms_tiny']}/"
            f"{c['pot_prod_terms']}")
    if device == "B200":
        out(f"  (2i) RZ24(carry + exact sum) identity on loss-free groups: checked {c['rz_checked']}, "
            f"mismatches {c['rz_mismatch']}, unchecked (int64 span) {c['rz_unchecked']}")
        for ce_ in st.counterexamples:
            out(f"    counterexample group {ce_[0]} cell ({ce_[1]},{ce_[2]}): rz {ce_[3]} vs model {ce_[4]}")
        bks = [b for b in ("g1", "g2-4", "g5-32", "g33+") if c[b + ":groups"]]
        out("  (3) by group index: " + "  ".join(
            f"{b}: n={c[b + ':groups']} none={c[b + ':cls_i'] / c[b + ':groups']:.3%} "
            f"carry-only={c[b + ':cls_ii'] / c[b + ':groups']:.3%} prod={c[b + ':cls_iii'] / c[b + ':groups']:.3%} "
            f"thr-carry={c[b + ':pot_carry_only'] / c[b + ':groups']:.3%} thr-prod={c[b + ':pot_prod'] / c[b + ':groups']:.3%}"
            for b in bks))
        for tn in tdefs:
            out(f"  (4) [{tn}] E_ub proves no pre-truncation of carry/non-tiny products: {c[tn + ':ub_proven'] / G:.4%};"
                f" truly none (shift test) {c[tn + ':ub_pot_ok'] / G:.4%}, (actual bits) {c[tn + ':ub_act_ok'] / G:.4%};"
                f" proven-but-lost {c[tn + ':ub_proven_but_lost']}")
            out(f"      by group index: " + "  ".join(
                f"{b}: proves {c[tn + ':' + b + ':ub_proven'] / c[b + ':groups']:.3%} "
                f"true {c[tn + ':' + b + ':ub_pot_ok'] / c[b + ':groups']:.3%}" for b in bks))
            la, lb = tdefs[tn]
            wp, wc = st.width_prod[tn], st.width_carry[tn]
            n = sum(wp.values())
            out(f"  (5) [{tn}] exact non-tiny product sum width in units 2^{max(la, 1) + max(lb, 1) - 20}: "
                f"max {max(wp)} bits, <=23 bits {sum(v for w_, v in wp.items() if w_ <= 23) / n:.4%}, "
                f"<=31 bits {sum(v for w_, v in wp.items() if w_ <= 31) / n:.4%}; with the incoming carry: max "
                f"{max(wc)} bits, <=23 {sum(v for w_, v in wc.items() if w_ <= 23) / n:.4%}, <=31 "
                f"{sum(v for w_, v in wc.items() if w_ <= 31) / n:.4%}")
    else:
        out(f"  window promotions (f32 RNE adds) that round: {window_inexact}/{window_adds}")
    fa = np.concatenate([x.reshape(-1) for x in fin_abs])
    pa = np.concatenate([x.reshape(-1) for x in part_abs])
    nzp = pa[pa > 0]
    out(f"  final cells differing from exact-RNE f32 {np.mean(diffs_rne):.4%}, from sequential f32 "
        f"{np.mean(diffs_seq):.4%}; max |C' - exact| {max(maxerr):.3g}")
    out(f"  |C'| range {fa[fa > 0].min():.4g} .. {fa.max():.4g} (median {np.median(fa):.4g}); "
        f"|partials| range {nzp.min():.4g} .. {nzp.max():.4g}")
    out(f"  time: build {tb:.1f}s, analysis {time.time() - t1:.1f}s")
    out()


def main():
    quick = "--quick" in sys.argv
    t0 = time.time()
    out("V4 FP8 accumulation statistics (golden_v4.py model; 16x16 tile; unit scales)")
    out("tiny95 / tiny99 = nonzero E4M3 cell whose exponent field is below its operand's 95% / 99% band")
    out("(bands from the config's own cells); 'strip' = cell rewritten by the downscale strip rule;")
    out("'strip+tiny' = strip cell, or nonzero cell below the 99% band of the non-strip cells;")
    out("a term 'loses bits' when its window-aligned value differs from its exact value.")
    out()
    plan = []
    for device in ("B200", "H100"):
        for kind in ("triangular", "zero"):
            plan.append((device, kind, 1024, [11, 12, 13, 14]))
            plan.append((device, kind, 4096, [21, 22]))
            if device == "B200" and not quick:
                plan.append((device, kind, 65536, [31]))
    for p in plan:
        run_config(*p)
    out(f"total time {time.time() - t0:.0f}s")
    with open(os.path.join(HERE, "stats_v4_out.txt"), "w") as fh:
        fh.write("\n".join(OUT_LINES) + "\n")


if __name__ == "__main__":
    main()
