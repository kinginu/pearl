//! Randomised differential tests of the Tensix arithmetic: the plaintext replay and census, the
//! AIR witness (constraints, lookups, multiplicities) and a literal port of the silicon-checked
//! reference replay must agree on every tile. Also bound hunters for the soundness notes.
//!
//! Quick sizes run by default; the `#[ignore]` tests are the large sizes:
//! `cargo test --release --lib matmul_tensix::fuzz_tests -- --ignored --nocapture`.

use core::borrow::Borrow;
use std::collections::BTreeMap;
use std::time::Instant;

use plonky2::field::goldilocks_field::GoldilocksField;
use plonky2::field::polynomial::PolynomialValues;
use plonky2::field::types::{Field, Field64, PrimeField64};
use plonky2_maybe_rayon::rayon::prelude::*;
use starky::constraint_consumer::ConstraintConsumer;
use starky::evaluation_frame::{StarkEvaluationFrame, StarkFrame};
use starky::stark::Stark;

use super::columns::*;
use super::ctl::matmul_tensix_lut_lookups;
use super::stark::{
    Fp32Triple, LANE_EXPONENT_OFFSET, MatmulStarkTensix, TensixProduct, fill_row_arithmetic, lane_witness, step_witness,
};
use super::witness::TensixLookupCounts;
use crate::v4::api::jackpot_policy::{JackpotPolicy, OperandStrip};
use crate::v4::api::public_params::Device;
use crate::v4::api::quantization::BuiltRows;
use crate::v4::api::utils::{TENSIX_LANE_PRODUCTS, Tensix};
use crate::v4::circuit::luts::{LutChecker, LutTable, TENSIX_MATMUL_LUT_TABLES, lut_trace, tensix_lut_tables};
use crate::v4::circuit::unpredictability::{LAMBDA_MAX, LAMBDA_MIN_LIVE, SKIP_THRESHOLD_OFFSET, lambda, skip};

const D: usize = 2;
type F = GoldilocksField;
type S = MatmulStarkTensix<F, D>;
type Row = [F; NUM_MATMUL_TENSIX_COLUMNS];

/// Literal port of `pip/tensix_replay.rs` (the replay verified against silicon), unchanged
/// apart from visibility.
#[allow(dead_code, clippy::manual_is_multiple_of)]
mod reference_port {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct RejectedOperand(pub u8);

    pub fn e4m3_to_bf16(byte: u8) -> Result<u16, RejectedOperand> {
        if byte & 0x7F == 0x7F {
            return Err(RejectedOperand(byte));
        }
        let (s, e, m) = ((byte >> 7) as u16, ((byte >> 3) & 0xF) as u16, (byte & 7) as u16);
        if e != 0 {
            return Ok((s << 15) | ((e + 120) << 7) | (m << 4));
        }
        if m == 0 {
            return Ok(s << 15);
        }
        let p = 15 - m.leading_zeros() as u16; // floor(log2 m)
        Ok((s << 15) | ((118 + p) << 7) | ((m - (1 << p)) << (7 - p)))
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Operand {
        pub sign: u32,
        pub exp: u32,
        pub man: u32,
    }

    impl Operand {
        pub const ZERO: Operand = Operand { sign: 0, exp: 0, man: 0 };
        pub fn zero(&self) -> bool {
            self.exp == 0
        }
    }

    pub fn bf16_operand(bf16: u16) -> Operand {
        let x = bf16 as u32;
        Operand {
            sign: x >> 15,
            exp: (x >> 7) & 0xFF,
            man: (x & 0x7F) << 3,
        }
    }

    pub fn e4m3_operand(byte: u8) -> Result<Operand, RejectedOperand> {
        Ok(bf16_operand(e4m3_to_bf16(byte)?))
    }

    pub fn srca_multiplier_bits(a: Operand) -> u32 {
        0x10 | (a.man >> 6)
    }

    pub fn srcb_multiplier_bits(b: Operand) -> u32 {
        0x40 | (b.man >> 4)
    }

    pub fn lane_sum_of_products(a: &[Operand], b: &[Operand]) -> (i64, i64) {
        let mut exp_sum = [0i64; 8];
        let mut max_exp_sum = 0i64;
        for i in 0..8 {
            exp_sum[i] = if a[i].zero() || b[i].zero() {
                0
            } else {
                (a[i].exp + b[i].exp) as i64
            };
            max_exp_sum = max_exp_sum.max(exp_sum[i]);
        }
        let mut sum = 0i64;
        for i in 0..8 {
            let product: i64 = if a[i].zero() || b[i].zero() {
                0
            } else {
                (srca_multiplier_bits(a[i]) * srcb_multiplier_bits(b[i])) as i64
            };
            let shift = max_exp_sum - exp_sum[i];
            let aligned = if shift >= 16 {
                0
            } else {
                (((product << 1) >> shift) + 1) >> 1
            };
            if a[i].sign != b[i].sign {
                sum -= aligned;
            } else {
                sum += aligned;
            }
        }
        let exp = (max_exp_sum - 127) & 0x3FF;
        if exp == 0 || exp >= 512 {
            return (0, 0);
        }
        (exp, sum)
    }

    pub fn shift_round(x: i64, n: i64) -> i64 {
        if n == 0 {
            x
        } else if n >= 63 {
            0
        } else {
            (x + (1i64 << (n - 1))) >> n
        }
    }

    pub fn lane_pair_result(r0: (i64, i64), r1: (i64, i64), dst_bits: u32) -> u32 {
        let d_sign = (dst_bits >> 31) as i64;
        let d_exp = ((dst_bits >> 23) & 0xFF) as i64;
        let d_man = (dst_bits & 0x7F_FFFF) as i64;
        let dst_zero = d_exp == 0;
        let dst_sign = if dst_zero { 0 } else { d_sign };
        let dst_man = if dst_zero { 0 } else { 0x80_0000 | d_man };

        let exp = r0.0.max(r1.0).max(d_exp);
        let mut acc = shift_round(r0.1 << 13, (exp - r0.0).min(31));
        acc += shift_round(r1.1 << 13, (exp - r1.0).min(31));
        let dst_term = shift_round(dst_man, (exp - d_exp).min(31));
        acc += if dst_sign != 0 { -dst_term } else { dst_term };

        let sign: u32 = (acc < 0) as u32;
        let mag = acc.unsigned_abs();
        if exp == 0 || mag == 0 {
            return 0;
        }
        let top = 63 - mag.leading_zeros() as i64;
        let mut result_exp = exp + top - 23;
        let normalized = mag << (28 - top);
        let mut rounded = (normalized >> 5) + ((normalized >> 4) & 1);
        if rounded >> 24 != 0 {
            rounded >>= 1;
            result_exp += 1;
        }
        let man = (rounded & 0x7F_FFFF) as u32;
        if result_exp <= 0 {
            0
        } else if result_exp >= 255 {
            (sign << 31) | (255 << 23)
        } else {
            (sign << 31) | ((result_exp as u32) << 23) | man
        }
    }

    pub fn mvmul_step_src(acc_bits: u32, srca: &[Operand; 16], srcb: &[Operand; 16]) -> u32 {
        let r0 = lane_sum_of_products(&srca[..8], &srcb[..8]);
        let r1 = lane_sum_of_products(&srca[8..], &srcb[8..]);
        lane_pair_result(r0, r1, acc_bits)
    }

    fn operands(x: &[u8]) -> Result<[Operand; 16], RejectedOperand> {
        let mut out = [Operand::ZERO; 16];
        for (o, &b) in out.iter_mut().zip(x) {
            *o = e4m3_operand(b)?;
        }
        Ok(out)
    }

    pub fn mvmul_step(acc_bits: u32, a16: &[u8], b16: &[u8]) -> Result<u32, RejectedOperand> {
        assert!(a16.len() == 16 && b16.len() == 16);
        Ok(mvmul_step_src(acc_bits, &operands(b16)?, &operands(a16)?))
    }

    pub fn matmul_tensix(a: &[u8], b: &[u8]) -> Result<u32, RejectedOperand> {
        assert!(a.len() == b.len() && a.len() % 32 == 0, "k must be a multiple of 32");
        let mut acc = 0u32;
        for g in (0..a.len()).step_by(16) {
            acc = mvmul_step(acc, &a[g..g + 16], &b[g..g + 16])?;
        }
        Ok(acc)
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct ProductDiag {
        pub shift: Option<i64>,
        pub product: i64,
        pub aligned: i64,
        pub lost: bool,
        pub vanished: bool,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct LaneDiag {
        pub max_exp_sum: Option<i64>,
        pub exp: i64,
        pub sum: i64,
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct StepDiag {
        pub lanes: [LaneDiag; 2],
        pub products: [ProductDiag; 16],
        pub common_exp: i64,
        pub lane_term_lost: [bool; 2],
        pub dst_term_lost: bool,
        pub result: u32,
    }

    pub fn step_diagnostics(acc_bits: u32, a16: &[u8], b16: &[u8]) -> Result<StepDiag, RejectedOperand> {
        let srca = operands(b16)?;
        let srcb = operands(a16)?;
        let mut products = [ProductDiag {
            shift: None,
            product: 0,
            aligned: 0,
            lost: false,
            vanished: false,
        }; 16];
        let mut lanes = [LaneDiag {
            max_exp_sum: None,
            exp: 0,
            sum: 0,
        }; 2];
        for lane in 0..2 {
            let (a, b) = (&srca[8 * lane..8 * lane + 8], &srcb[8 * lane..8 * lane + 8]);
            let es: Vec<Option<i64>> = (0..8)
                .map(|i| {
                    if a[i].zero() || b[i].zero() {
                        None
                    } else {
                        Some((a[i].exp + b[i].exp) as i64)
                    }
                })
                .collect();
            let mx = es.iter().flatten().max().copied();
            for i in 0..8 {
                if let (Some(e), Some(m)) = (es[i], mx) {
                    let p = (srca_multiplier_bits(a[i]) * srcb_multiplier_bits(b[i])) as i64;
                    let s = m - e;
                    let al = if s >= 16 { 0 } else { (((p << 1) >> s) + 1) >> 1 };
                    let exact = s < 16 && (al << s) == p;
                    products[8 * lane + i] = ProductDiag {
                        shift: Some(s),
                        product: p,
                        aligned: al,
                        lost: !exact,
                        vanished: al == 0,
                    };
                }
            }
            let (exp, sum) = lane_sum_of_products(a, b);
            lanes[lane] = LaneDiag {
                max_exp_sum: mx.map(|m| m - 254),
                exp,
                sum,
            };
        }
        let d_exp = ((acc_bits >> 23) & 0xFF) as i64;
        let common = lanes[0].exp.max(lanes[1].exp).max(d_exp);
        let low_bits = |x: i64, n: i64| x & ((1i64 << n.min(31)) - 1) != 0;
        let dst_man = if d_exp == 0 {
            0
        } else {
            0x80_0000 | (acc_bits & 0x7F_FFFF) as i64
        };
        Ok(StepDiag {
            lanes,
            products,
            common_exp: common,
            lane_term_lost: [
                low_bits(lanes[0].sum << 13, common - lanes[0].exp),
                low_bits(lanes[1].sum << 13, common - lanes[1].exp),
            ],
            dst_term_lost: low_bits(dst_man, common - d_exp),
            result: mvmul_step_src(acc_bits, &srca, &srcb),
        })
    }
}

// ==================================================================================================
// Random sources and operand families
// ==================================================================================================

pub(crate) struct SplitMix64(pub u64);

impl SplitMix64 {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub(crate) fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn chance(&mut self, per_mille: u64) -> bool {
        self.below(1000) < per_mille
    }
}

fn byte_uniform(x: u64) -> u8 {
    let b = (x & 0xFF) as u8;
    if b & 0x7F == 0x7F { b ^ 1 } else { b }
}

fn byte_realistic(x: u64) -> u8 {
    let e = if x % 100 < 8 { 4 } else { 9 + (x >> 8) % 6 };
    ((((x >> 19) & 1) << 7) | (e << 3) | ((x >> 16) & 7)) as u8
}

fn byte_sparse(x: u64) -> u8 {
    if x.is_multiple_of(4) {
        if (x >> 2) & 1 == 1 { 0x80 } else { 0x00 }
    } else {
        byte_uniform(x >> 8)
    }
}

/// A random non-NaN code whose decoded exponent `E` (value in `[2^E, 2^(E+1))`) is `e`.
fn code_with_exponent(e: i64, x: u64) -> u8 {
    assert!((-9..=8).contains(&e), "E4M3 exponents span [-9, 8]");
    let sign = (((x >> 8) & 1) as u8) << 7;
    let code = match e {
        -9 => 1,
        -8 => 2 + (x & 1) as u8,
        -7 => 4 + (x & 3) as u8,
        _ => (((e + 7) as u8) << 3) | (x & 7) as u8,
    };
    sign | if code == 0x7F { 0x7E } else { code }
}

/// Splits a product exponent `t in [-18, 16]` into operand exponents.
fn split_exponent(t: i64, rng: &mut SplitMix64) -> (i64, i64) {
    let lo = (t - 8).max(-9);
    let hi = (t + 9).min(8);
    let ea = lo + rng.below((hi - lo + 1) as u64) as i64;
    (ea, t - ea)
}

pub(crate) const FAMILIES: [&str; 11] = [
    "realistic",
    "uniform",
    "sparse",
    "subnormal",
    "saturated",
    "signed_zero",
    "cancel",
    "shift_ramp",
    "acc_dominates",
    "lanes_dominate",
    "mixed",
];

/// Per-position schedule shared by every row: operand exponents (or zero) so that every cell
/// of the tile sees the same product exponents; mantissas and signs stay per row.
#[derive(Clone, Copy)]
enum Slot {
    Zero,
    Exp(i64, i64),
}

fn scheduled_tile(schedule: &[Slot], h: usize, w: usize, rng: &mut SplitMix64) -> (Vec<u8>, Vec<u8>) {
    let k = schedule.len();
    let mut side = |rows: usize, first: bool| -> Vec<u8> {
        let mut out = vec![0u8; rows * k];
        for r in 0..rows {
            for (u, slot) in schedule.iter().enumerate() {
                out[r * k + u] = match *slot {
                    Slot::Zero => ((rng.next() & 1) as u8) << 7,
                    Slot::Exp(ea, eb) => code_with_exponent(if first { ea } else { eb }, rng.next()),
                };
            }
        }
        out
    };
    let a = side(h, true);
    let b = side(w, false);
    (a, b)
}

/// One tile of `family`; `a` is `h x k`, `b` is `w x k`, row-major.
pub(crate) fn family_tile(family: &str, h: usize, w: usize, k: usize, rng: &mut SplitMix64) -> (Vec<u8>, Vec<u8>) {
    let simple = |byte: fn(u64) -> u8, rng: &mut SplitMix64| -> (Vec<u8>, Vec<u8>) {
        let a = (0..h * k).map(|_| byte(rng.next())).collect();
        let b = (0..w * k).map(|_| byte(rng.next())).collect();
        (a, b)
    };
    match family {
        "realistic" => simple(byte_realistic, rng),
        "uniform" => simple(byte_uniform, rng),
        "sparse" => simple(byte_sparse, rng),
        "subnormal" => simple(
            |x| {
                let sign = (((x >> 40) & 1) as u8) << 7;
                match x % 8 {
                    0 => sign,
                    1 => sign | 0x08 | ((x >> 8) & 7) as u8,
                    _ => sign | (1 + (x >> 8) % 7) as u8,
                }
            },
            rng,
        ),
        "saturated" => simple(
            |x| {
                let sign = (((x >> 40) & 1) as u8) << 7;
                match x % 32 {
                    0 => byte_uniform(x >> 8),
                    1 => sign,
                    _ => sign | 0x7E,
                }
            },
            rng,
        ),
        "signed_zero" => simple(|x| ((x & 1) as u8) << 7, rng),
        "cancel" => {
            // Exact cancellation pairs, alternating-sign squares and a negated second half.
            let base = if rng.chance(500) { byte_realistic } else { byte_uniform };
            let (mut a, mut b) = simple(base, rng);
            let lanes = k / TENSIX_LANE_PRODUCTS;
            let modes: Vec<u64> = (0..lanes).map(|_| rng.below(4)).collect();
            for (rows, side, data) in [(h, 0, &mut a), (w, 1, &mut b)] {
                for r in 0..rows {
                    let row = &mut data[r * k..(r + 1) * k];
                    for (lane, &mode) in modes.iter().enumerate() {
                        let p = lane * TENSIX_LANE_PRODUCTS;
                        match mode {
                            // (x, y), (x, -y): every pair cancels exactly.
                            0 => {
                                for j in (0..8).step_by(2) {
                                    row[p + j + 1] = if side == 0 { row[p + j] } else { row[p + j] ^ 0x80 };
                                }
                            }
                            // Squares with alternating signs on one side.
                            1 => {
                                for j in 0..8 {
                                    row[p + j] = (row[p] & 0x7F) | if side == 1 && j % 2 == 1 { 0x80 } else { 0 };
                                }
                                if row[p] & 0x7F == 0 {
                                    row[p..p + 8].fill(0x38 | if side == 1 { 0x80 } else { 0 });
                                }
                            }
                            _ => {}
                        }
                    }
                    if side == 1 && k >= 64 && rng.chance(500) {
                        let half = k / 2;
                        for u in 0..half {
                            row[half + u] = row[u] ^ 0x80;
                        }
                    } else if side == 0 && k >= 64 {
                        let half = k / 2;
                        let (lo, hi) = row.split_at_mut(half);
                        hi[..half].copy_from_slice(&lo[..half]);
                    }
                }
            }
            (a, b)
        }
        "shift_ramp" => {
            // Each lane: one anchor product, the others swept through lane shifts 0..=34.
            let mut schedule = Vec::with_capacity(k);
            let mut s = rng.below(35) as i64;
            for _ in 0..k / TENSIX_LANE_PRODUCTS {
                let span = if rng.chance(500) { 1 } else { 35 };
                let anchor = 16 - rng.below(span) as i64;
                let (ea, eb) = split_exponent(anchor, rng);
                schedule.push(Slot::Exp(ea, eb));
                for _ in 1..TENSIX_LANE_PRODUCTS {
                    if rng.chance(100) {
                        schedule.push(Slot::Zero);
                        continue;
                    }
                    let t = (anchor - s).max(-18);
                    s = (s + 1) % 35;
                    let (ea, eb) = split_exponent(t, rng);
                    schedule.push(Slot::Exp(ea, eb));
                }
            }
            scheduled_tile(&schedule, h, w, rng)
        }
        "acc_dominates" | "lanes_dominate" => {
            // Alternating blocks of large and tiny products, at least 24 binades apart.
            let acc_first = family == "acc_dominates";
            let mut schedule = Vec::with_capacity(k);
            let mut big = acc_first;
            while schedule.len() < k {
                let len = (16 * (1 + rng.below(4)) as usize).min(k - schedule.len());
                for _ in 0..len {
                    let t = if big {
                        10 + rng.below(7) as i64
                    } else {
                        -18 + rng.below(5) as i64
                    };
                    schedule.push(if rng.chance(50) {
                        Slot::Zero
                    } else {
                        let (ea, eb) = split_exponent(t, rng);
                        Slot::Exp(ea, eb)
                    });
                }
                if rng.chance(700) {
                    big = !big;
                }
            }
            scheduled_tile(&schedule, h, w, rng)
        }
        "mixed" => {
            // Every 8-product lane drawn from another family.
            let pick = ["realistic", "uniform", "sparse", "subnormal", "saturated", "signed_zero"];
            let (mut a, mut b) = (vec![0u8; h * k], vec![0u8; w * k]);
            for lane in 0..k / TENSIX_LANE_PRODUCTS {
                let fam = pick[rng.below(pick.len() as u64) as usize];
                let (la, lb) = family_tile(fam, h, w, 32, rng);
                for r in 0..h {
                    a[r * k + lane * 8..r * k + lane * 8 + 8].copy_from_slice(&la[r * 32..r * 32 + 8]);
                }
                for r in 0..w {
                    b[r * k + lane * 8..r * k + lane * 8 + 8].copy_from_slice(&lb[r * 32..r * 32 + 8]);
                }
            }
            (a, b)
        }
        other => panic!("unknown family {other}"),
    }
}

/// Summand scores: uniform over the in-scheme range, or close to the skip threshold.
fn random_lambdas(len: usize, rng: &mut SplitMix64) -> Vec<u64> {
    let near = rng.chance(500);
    (0..len)
        .map(|_| {
            if near {
                let grid = 130 + rng.below(50);
                let half = (128 * grid + SKIP_THRESHOLD_OFFSET) / 2;
                (half + rng.below(257)).saturating_sub(128).clamp(LAMBDA_MIN_LIVE, LAMBDA_MAX)
            } else {
                LAMBDA_MIN_LIVE + rng.below(LAMBDA_MAX - LAMBDA_MIN_LIVE + 1)
            }
        })
        .collect()
}

pub(crate) fn sample_shape(rng: &mut SplitMix64, max_rows: usize) -> (usize, usize, usize) {
    let k = match rng.below(10) {
        0..=3 => 32 * (1 + rng.below(3) as usize),
        4..=7 => 32 * (1 + rng.below(32) as usize),
        _ => 32 * (1 + rng.below(128) as usize),
    };
    let (h, w) = match rng.below(10) {
        0 => (1, 1),
        1 => (1, 16 + rng.below(49) as usize),
        2 => (16 + rng.below(49) as usize, 1),
        3 => (32 + rng.below(33) as usize, 32 + rng.below(33) as usize),
        _ => (1 + rng.below(32) as usize, 1 + rng.below(32) as usize),
    };
    // Bound the trace: shrink k first, then the tile.
    let mut k = k;
    while h * w * k / 32 > max_rows && k > 32 {
        k = (k / 2).div_ceil(32) * 32;
    }
    let (mut h, mut w) = (h, w);
    while h * w * k / 32 > max_rows {
        if h >= w { h = h.div_ceil(2) } else { w = w.div_ceil(2) }
    }
    (h, w, k)
}

// ==================================================================================================
// Trace helpers
// ==================================================================================================

fn signed(x: F) -> i64 {
    let v = x.to_canonical_u64();
    if v > F::ORDER / 2 {
        -((F::ORDER - v) as i64)
    } else {
        v as i64
    }
}

fn row_of(columns: &[Vec<F>], r: usize) -> Row {
    core::array::from_fn(|c| columns[c][r])
}

/// Rows whose constraints do not vanish (the wrap pair included).
fn constraint_violations(program: &S, columns: &[Vec<F>]) -> Vec<usize> {
    let n = columns[0].len();
    let pis = program.public_inputs();
    let mut bad = Vec::new();
    let mut lv = row_of(columns, 0);
    for i in 0..n {
        let nv = row_of(columns, (i + 1) % n);
        let frame = StarkFrame::from_values(&lv, &nv, &pis);
        let mut consumer = ConstraintConsumer::new(
            vec![F::from_canonical_u64(2), F::from_canonical_u64(0x876543210)],
            F::from_bool(i != n - 1),
            F::from_bool(i == 0),
            F::from_bool(i == n - 1),
        );
        program.eval_packed_generic(&frame, &mut consumer);
        if consumer.accumulators().into_iter().any(|acc| acc != F::ZERO) {
            bad.push(i);
        }
        lv = nv;
    }
    bad
}

fn add_counts(total: &mut TensixLookupCounts, other: &TensixLookupCounts) {
    for (dst, src) in [
        (&mut total.tensix_align, &other.tensix_align),
        (&mut total.tensix_shift, &other.tensix_shift),
        (&mut total.width32, &other.width32),
        (&mut total.bytes2, &other.bytes2),
        (&mut total.range16, &other.range16),
    ] {
        for (d, s) in dst.iter_mut().zip(src) {
            *d += s;
        }
    }
    total.out_of_domain += other.out_of_domain;
}

/// The committed tables serve every lookup of `columns`, and their multiplicities equal `counts`;
/// with `ctl`, the looking and looked sides also balance as multisets.
fn check_lookups_against_tables(
    columns: Vec<PolynomialValues<F>>,
    pis: &[F],
    counts: &TensixLookupCounts,
    ctl: bool,
    name: &str,
) {
    let lookups = matmul_tensix_lut_lookups::<F>();
    let mut checker = LutChecker::<F>::new(&tensix_lut_tables());
    checker
        .check_trace(&lookups, &columns, pis, name)
        .unwrap_or_else(|e| panic!("{name}: unserved lookup: {e}"));
    let flat = |table: LutTable| -> Vec<u64> {
        checker
            .multiplicities
            .table_columns::<F>(table)
            .into_iter()
            .flat_map(|slot| slot.into_iter().take(1 << 16).collect::<Vec<_>>())
            .map(|x| x.to_canonical_u64())
            .collect()
    };
    let pad = |v: &[u64], len: usize| -> Vec<u64> {
        let mut v = v.to_vec();
        v.resize(len, 0);
        v
    };
    let align = flat(LutTable::TensixAlign);
    assert_eq!(
        align,
        pad(&counts.tensix_align, align.len()),
        "{name}: TensixAlign multiplicities"
    );
    let shift = flat(LutTable::TensixShift);
    assert_eq!(shift[..256], counts.tensix_shift[..], "{name}: TensixShift multiplicities");
    let width = flat(LutTable::Width32);
    assert_eq!(width[..32], counts.width32[1..33], "{name}: Width32 multiplicities");
    assert_eq!(flat(LutTable::Bytes2), counts.bytes2, "{name}: Bytes2 multiplicities");
    assert_eq!(flat(LutTable::Range16), counts.range16, "{name}: Range16 multiplicities");
    assert_eq!(counts.out_of_domain, 0, "{name}: out-of-domain lookups");
    for table in tensix_lut_tables() {
        if !TENSIX_MATMUL_LUT_TABLES.contains(&table) {
            assert_eq!(checker.multiplicities.table_total(table), 0, "{name}: {table:?}");
        }
    }

    if ctl {
        use starky::cross_table_lookup::debug_utils::check_ctls;

        use crate::v4::circuit::ctl::{NUM_TABLES, Table, lut_cross_table_lookups};
        let inventory = [(Table::Matmul as usize, lookups.clone())];
        let ctls = lut_cross_table_lookups::<F>(&TENSIX_MATMUL_LUT_TABLES, &inventory);
        let mut batch: Vec<Vec<PolynomialValues<F>>> = vec![Vec::new(); NUM_TABLES];
        batch[Table::Matmul as usize] = columns;
        for table in TENSIX_MATMUL_LUT_TABLES {
            batch.push(lut_trace::<F>(table, checker.multiplicities.table_columns(table)));
        }
        let mut public_inputs = vec![Vec::new(); batch.len()];
        public_inputs[Table::Matmul as usize] = pis.to_vec();
        check_ctls(&batch, &public_inputs, &ctls, &Default::default());
    }
}

// ==================================================================================================
// Intermediate extremes and coverage
// ==================================================================================================

/// An extreme value and where it was reached.
#[derive(Clone, Debug, Default)]
pub(crate) struct Extreme {
    pub(crate) value: Option<i64>,
    pub(crate) at: String,
}

impl Extreme {
    fn offer_max(&mut self, value: i64, at: impl FnOnce() -> String) {
        if self.value.is_none_or(|v| value > v) {
            *self = Self {
                value: Some(value),
                at: at(),
            };
        }
    }

    fn offer_min(&mut self, value: i64, at: impl FnOnce() -> String) {
        if self.value.is_none_or(|v| value < v) {
            *self = Self {
                value: Some(value),
                at: at(),
            };
        }
    }

    fn merge_max(&mut self, other: &Self) {
        if let Some(v) = other.value {
            self.offer_max(v, || other.at.clone());
        }
    }

    fn merge_min(&mut self, other: &Self) {
        if let Some(v) = other.value {
            self.offer_min(v, || other.at.clone());
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Stats {
    pub(crate) tiles: usize,
    pub(crate) cells: usize,
    pub(crate) rows: usize,
    pub(crate) max_abs_lane_sum: Extreme,
    pub(crate) max_abs_v: Extreme,
    pub(crate) min_x: Extreme,
    pub(crate) max_x: Extreme,
    pub(crate) min_r: Extreme,
    pub(crate) max_r: Extreme,
    pub(crate) max_width: Extreme,
    pub(crate) min_e_cell: Extreme,
    pub(crate) max_e_cell: Extreme,
    pub(crate) max_certificate: Extreme,
    pub(crate) min_certificate: Extreme,
    /// Lane shifts `anchor - E_j` of live products.
    pub(crate) align_shifts: BTreeMap<u64, u64>,
    pub(crate) alignment_ties: u64,
    pub(crate) term_ties: u64,
    pub(crate) final_ties: u64,
    pub(crate) carries: u64,
    pub(crate) cancellations: u64,
    pub(crate) acc_dominates: u64,
    pub(crate) lanes_dominate: u64,
    pub(crate) capped_shifts: u64,
    pub(crate) skipped: u64,
    pub(crate) kept: u64,
    pub(crate) families: BTreeMap<String, usize>,
}

impl Stats {
    fn merge(&mut self, o: &Stats) {
        self.tiles += o.tiles;
        self.cells += o.cells;
        self.rows += o.rows;
        self.max_abs_lane_sum.merge_max(&o.max_abs_lane_sum);
        self.max_abs_v.merge_max(&o.max_abs_v);
        self.min_x.merge_min(&o.min_x);
        self.max_x.merge_max(&o.max_x);
        self.min_r.merge_min(&o.min_r);
        self.max_r.merge_max(&o.max_r);
        self.max_width.merge_max(&o.max_width);
        self.min_e_cell.merge_min(&o.min_e_cell);
        self.max_e_cell.merge_max(&o.max_e_cell);
        self.max_certificate.merge_max(&o.max_certificate);
        self.min_certificate.merge_min(&o.min_certificate);
        for (s, n) in &o.align_shifts {
            *self.align_shifts.entry(*s).or_default() += n;
        }
        self.alignment_ties += o.alignment_ties;
        self.term_ties += o.term_ties;
        self.final_ties += o.final_ties;
        self.carries += o.carries;
        self.cancellations += o.cancellations;
        self.acc_dominates += o.acc_dominates;
        self.lanes_dominate += o.lanes_dominate;
        self.capped_shifts += o.capped_shifts;
        self.skipped += o.skipped;
        self.kept += o.kept;
        for (f, n) in &o.families {
            *self.families.entry(f.clone()).or_default() += n;
        }
    }

    /// Scans one live row of a trace; `label` names the row for the report.
    fn scan_row(&mut self, view: &MatmulTensixColumnsView<F>, label: &dyn Fn() -> String) {
        let v = |x: F| x.to_canonical_u64();
        for l in 0..LANES_PER_ROW {
            let sum: i64 = (0..LANE_WIDTH)
                .map(|j| signed(view.aligned_products[l * LANE_WIDTH + j]))
                .sum();
            self.max_abs_lane_sum.offer_max(sum.abs(), label);
            let anchor = v(view.lanes[l].anchor);
            for j in 0..LANE_WIDTH {
                let i = l * LANE_WIDTH + j;
                let e = v(view.product_exponents[i]);
                if e == 0 {
                    continue;
                }
                let shift = anchor - e;
                *self.align_shifts.entry(shift).or_default() += 1;
                let p = TensixProduct::new(v(view.operand_codes_a[i]) as u8, v(view.operand_codes_b[i]) as u8).p;
                if (1..13).contains(&shift) && p % (1 << shift) == 1 << (shift - 1) {
                    self.alignment_ties += 1;
                }
            }
        }
        for s in 0..STEPS_PER_ROW {
            let st = &view.steps[s];
            let x = v(st.common_exponent);
            let de = if s == 0 {
                v(view.acc_in_exponent)
            } else {
                v(view.steps[0].out_exponent)
            };
            let lanes = [&view.lanes[2 * s], &view.lanes[2 * s + 1]];
            let any_live = lanes.iter().any(|l| l.live == F::ONE);
            if x != 0 {
                self.min_x.offer_min(x as i64, label);
                self.max_x.offer_max(x as i64, label);
            }
            for t in [&view.lane_terms[2 * s], &view.lane_terms[2 * s + 1], &st.acc_term] {
                let power = v(t.shift_power);
                let rem = v(t.remainder_lo) | (v(t.remainder_hi) << 16);
                if power > 1 && rem == 0 {
                    self.term_ties += 1;
                }
                if power == 1 << 29 {
                    self.capped_shifts += 1;
                }
            }
            for lane in lanes {
                if lane.live == F::ONE && de != 0 {
                    let xl = v(lane.anchor) + LANE_EXPONENT_OFFSET;
                    if de >= xl + 24 {
                        self.acc_dominates += 1;
                    }
                    if xl >= de + 24 {
                        self.lanes_dominate += 1;
                    }
                }
            }
            if st.sum_is_zero == F::ONE {
                if any_live || de != 0 {
                    self.cancellations += 1;
                }
                continue;
            }
            self.max_abs_v.offer_max(v(st.sum_abs) as i64, label);
            self.max_width.offer_max(v(st.sum_width) as i64, label);
            let r = v(st.out_exponent) as i64;
            self.min_r.offer_min(r, label);
            self.max_r.offer_max(r, label);
            let trunc = v(st.truncation_power);
            if trunc > 1 && 2 * v(st.normalized_remainder) == trunc {
                self.final_ties += 1;
            }
            self.carries += v(st.round_carry);
        }
        let e_cell = v(view.e_cell);
        if e_cell != 0 {
            self.min_e_cell.offer_min(e_cell as i64, label);
        }
        self.max_e_cell.offer_max(e_cell as i64, label);
        if view.cell_nonzero == F::ONE {
            for i in 0..GROUP_WIDTH {
                if view.skip_flag[i] == F::ONE {
                    self.skipped += 1;
                    continue;
                }
                self.kept += 1;
                let grid = v(view.lanes[lane_of(i)].grid);
                let certificate =
                    (v(view.lambda_a[i]) + v(view.lambda_b[i])) as i64 - 128 * grid as i64 - SKIP_THRESHOLD_OFFSET as i64;
                self.max_certificate.offer_max(certificate, label);
                self.min_certificate.offer_min(certificate, label);
            }
        }
    }

    pub(crate) fn report(&self, title: &str) {
        let show = |e: &Extreme| format!("{:?} at {}", e.value, e.at);
        println!("== {title}: {} tiles, {} cells, {} rows", self.tiles, self.cells, self.rows);
        println!("  families: {:?}", self.families);
        println!("  max |S_L| = {}", show(&self.max_abs_lane_sum));
        println!("  max |V| = {}", show(&self.max_abs_v));
        println!("  X range = [{}] .. [{}]", show(&self.min_x), show(&self.max_x));
        println!("  R range = [{}] .. [{}]", show(&self.min_r), show(&self.max_r));
        println!("  max width = {}", show(&self.max_width));
        println!(
            "  E_CELL range = [{}] .. [{}]",
            show(&self.min_e_cell),
            show(&self.max_e_cell)
        );
        println!(
            "  certificate range = [{}] .. [{}]",
            show(&self.min_certificate),
            show(&self.max_certificate)
        );
        println!("  lane shifts seen: {:?}", self.align_shifts);
        println!(
            "  ties: alignment {}, term {}, final {}; carries {}; cancellations to zero {}; acc dominates {}, lanes dominate {}; capped term shifts {}; summands skipped {} kept {}",
            self.alignment_ties,
            self.term_ties,
            self.final_ties,
            self.carries,
            self.cancellations,
            self.acc_dominates,
            self.lanes_dominate,
            self.capped_shifts,
            self.skipped,
            self.kept
        );
    }

    /// The claimed bounds of the soundness notes hold on everything scanned.
    pub(crate) fn assert_claimed_bounds(&self) {
        let le = |e: &Extreme, bound: i64, what: &str| {
            if let Some(v) = e.value {
                assert!(v <= bound, "{what} {v} exceeds the claimed {bound} at {}", e.at);
            }
        };
        let ge = |e: &Extreme, bound: i64, what: &str| {
            if let Some(v) = e.value {
                assert!(v >= bound, "{what} {v} is below the claimed {bound} at {}", e.at);
            }
        };
        le(&self.max_abs_lane_sum, 28_800, "|S_L|");
        le(&self.max_abs_v, 488_636_415, "|V|");
        le(&self.max_x, 254, "X");
        ge(&self.min_r, 86, "R");
        le(&self.max_r, 254, "R");
        le(&self.max_width, 29, "width");
        le(&self.max_e_cell, 172, "E_CELL");
        le(&self.max_certificate, 46_974, "certificate key");
        ge(&self.min_certificate, 0, "certificate key");
    }
}

// ==================================================================================================
// Tile-level triple agreement
// ==================================================================================================

/// One fuzzed tile: inputs, AIR witness and every cross-check except the batched lookup walk.
struct TileResult {
    columns: Vec<Vec<F>>,
    pis: Vec<F>,
    counts: TensixLookupCounts,
    stats: Stats,
}

fn strip(codes: &[u8]) -> OperandStrip {
    OperandStrip {
        clean: Vec::new(),
        built: BuiltRows {
            noised_part: codes.to_vec(),
            alpha: Vec::new(),
            beta: Vec::new(),
            l2: Vec::new(),
        },
    }
}

/// Runs the three implementations on one tile and asserts agreement.
#[allow(clippy::too_many_arguments)]
fn check_tile(
    label: &str,
    a: &[u8],
    b: &[u8],
    la: &[u64],
    lb: &[u64],
    h: usize,
    w: usize,
    k: usize,
    row_major: bool,
) -> TileResult {
    let program = S::new(h, w, k);
    let rpc = program.rows_per_cell();

    // (1) Plaintext: replay, policy replay and the census grids.
    let tile: Vec<u32> = Device::Tensix
        .matmul_fp8(a, b, None, h, w, k)
        .unwrap_or_else(|e| panic!("{label}: plaintext replay failed: {e:#}"))
        .iter()
        .map(|x| x.to_bits())
        .collect();
    let (policy_tile, exponents) = Tensix {}.matmul_fp8_policy_replay(a, b, h, w, k).unwrap();
    assert_eq!(
        policy_tile.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
        tile,
        "{label}: policy replay"
    );
    let (census_tile, grids) = JackpotPolicy::for_device(Device::Tensix)
        .census_grids(&strip(a), &strip(b), k, h, w)
        .unwrap();
    assert_eq!(
        census_tile.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
        tile,
        "{label}: census tile"
    );

    // (3) The reference replay port, cell by cell.
    for cell in 0..h * w {
        let (r, c) = (cell / w, cell % w);
        let want = reference_port::matmul_tensix(&a[r * k..(r + 1) * k], &b[c * k..(c + 1) * k]).unwrap();
        assert_eq!(
            tile[cell], want,
            "{label}: cell {cell} plaintext {:#010x} vs reference {want:#010x}",
            tile[cell]
        );
    }

    // (2) The AIR witness.
    let witness = program.generate_witness(a, b, la, lb, true);
    let fill = &witness.fill;
    assert_eq!(fill.cell_words, tile, "{label}: AIR cell words");
    let skips: Vec<u64> = (0..h * w)
        .map(|cell| {
            (0..k)
                .filter(|&u| {
                    skip(
                        la[cell / w * k + u],
                        lb[cell % w * k + u],
                        grids[cell][u / TENSIX_LANE_PRODUCTS],
                    )
                })
                .count() as u64
        })
        .collect();
    assert_eq!(fill.census.cell_skips, skips, "{label}: skip counts");
    for cell in 0..h * w {
        let e_cell = exponents[cell].m_cell.map_or(0, |m| (m + 139) as u16);
        assert_eq!(fill.census.e_cell[cell], e_cell, "{label}: cell {cell} E_CELL");
        assert_eq!(grids[cell].len(), k / TENSIX_LANE_PRODUCTS);
        for j in 0..rpc {
            let got = fill.census.lane_grids[cell * rpc + j].map(u64::from);
            assert_eq!(got[..], grids[cell][4 * j..4 * j + 4], "{label}: cell {cell} row {j} grids");
        }
    }

    // The committed columns: cell words and census at cell-final rows; every constraint.
    let mut stats = Stats::default();
    let col = |c: usize, r: usize| witness.columns[c][r].to_canonical_u64();
    let m = &MATMUL_TENSIX_COL_MAP;
    for cell in 0..h * w {
        let last = (cell + 1) * rpc - 1;
        assert_eq!(col(m.is_cell_final, last), 1);
        let word = col(m.cell_result_f32_lo, last) | (col(m.cell_result_f32_hi, last) << 16);
        assert_eq!(word as u32, tile[cell], "{label}: committed word of cell {cell}");
        assert_eq!(
            col(m.cell_skips, last),
            skips[cell],
            "{label}: committed skips of cell {cell}"
        );
    }
    let bad = constraint_violations(&program, &witness.columns);
    assert!(
        bad.is_empty(),
        "{label}: constraints fail on rows {:?}",
        &bad[..bad.len().min(8)]
    );
    for r in 0..program.live_rows() {
        let row = row_of(&witness.columns, r);
        let view: &MatmulTensixColumnsView<F> = row.borrow();
        stats.scan_row(view, &|| format!("{label} cell {} row {}", r / rpc, r % rpc));
    }

    // The row-major reference trace equals the direct fill.
    if row_major {
        let (rows, pis) = program.generate_trace(a, b, la, lb);
        assert_eq!(pis, witness.public_inputs);
        for (r, row) in rows.iter().enumerate() {
            for c in 0..NUM_MATMUL_TENSIX_COLUMNS {
                assert_eq!(row[c], witness.columns[c][r], "{label}: row-major trace column {c} row {r}");
            }
        }
    }

    stats.tiles = 1;
    stats.cells = h * w;
    stats.rows = program.num_rows();
    TileResult {
        counts: witness.fill.lookups.clone().expect("counted"),
        pis: witness.public_inputs.to_vec(),
        columns: witness.columns,
        stats,
    }
}

/// `tiles` random tiles in batches; returns the merged statistics.
pub(crate) fn run_tile_fuzz(tiles: usize, seed: u64, max_rows: usize, batch_rows: usize, ctl_every: usize) -> Stats {
    let start = Instant::now();
    let mut total = Stats::default();
    let mut next = 0usize;
    let mut batch_index = 0usize;
    while next < tiles {
        // Pick the batch's tiles up front so the shape draw is independent of the thread count.
        let mut ids = Vec::new();
        let mut rows = 0usize;
        while next < tiles && (ids.is_empty() || rows < batch_rows) {
            let mut rng = SplitMix64(seed ^ (next as u64).wrapping_mul(0xD1B5_4A32_D192_ED03));
            let (h, w, k) = sample_shape(&mut rng, max_rows);
            rows += S::new(h, w, k).num_rows();
            ids.push(next);
            next += 1;
        }
        let results: Vec<TileResult> = ids
            .par_iter()
            .map(|&t| {
                let mut rng = SplitMix64(seed ^ (t as u64).wrapping_mul(0xD1B5_4A32_D192_ED03));
                let (h, w, k) = sample_shape(&mut rng, max_rows);
                let family = FAMILIES[t % FAMILIES.len()];
                let (a, b) = family_tile(family, h, w, k, &mut rng);
                let la = random_lambdas(h * k, &mut rng);
                let lb = random_lambdas(w * k, &mut rng);
                let label = format!("tile {t} seed {seed:#x} ({h}x{w}x{k}, {family})");
                let mut result = check_tile(&label, &a, &b, &la, &lb, h, w, k, t % 64 == 0);
                result.stats.families.insert(family.to_string(), 1);
                result
            })
            .collect();

        // Batched lookup walk over the concatenated traces (their length need not be a power of two). The multiset balance check runs on a
        // leading sub-batch: its checker expands every multiplicity (capped at 2^24).
        let ctl = batch_index.is_multiple_of(ctl_every);
        let mut counts = TensixLookupCounts::default();
        let mut stats = Stats::default();
        let mut columns: Vec<Vec<F>> = vec![Vec::new(); NUM_MATMUL_TENSIX_COLUMNS];
        let mut ctl_part: Option<(Vec<Vec<F>>, TensixLookupCounts)> =
            ctl.then(|| (vec![Vec::new(); NUM_MATMUL_TENSIX_COLUMNS], TensixLookupCounts::default()));
        let pis = results[0].pis.clone();
        for result in results {
            add_counts(&mut counts, &result.counts);
            stats.merge(&result.stats);
            if let Some((part, part_counts)) = ctl_part.as_mut()
                && (part[0].is_empty() || part[0].len() + result.columns[0].len() <= 1 << 15)
            {
                add_counts(part_counts, &result.counts);
                for (dst, src) in part.iter_mut().zip(&result.columns) {
                    dst.extend_from_slice(src);
                }
            }
            for (dst, src) in columns.iter_mut().zip(result.columns) {
                dst.extend(src);
            }
        }
        let polys: Vec<PolynomialValues<F>> = columns.into_iter().map(|values| PolynomialValues { values }).collect();
        let name = format!("batch {batch_index} (tiles {}..{next})", next - ids.len());
        check_lookups_against_tables(polys, &pis, &counts, false, &name);
        if let Some((part, part_counts)) = ctl_part {
            let polys: Vec<PolynomialValues<F>> = part.into_iter().map(|values| PolynomialValues { values }).collect();
            check_lookups_against_tables(polys, &pis, &part_counts, true, &format!("{name}, balance sub-batch"));
        }
        total.merge(&stats);
        batch_index += 1;
        if batch_index.is_multiple_of(8) {
            println!(
                "  {} tiles, {} cells, {} rows, {:.1}s",
                total.tiles,
                total.cells,
                total.rows,
                start.elapsed().as_secs_f64()
            );
        }
    }
    println!(
        "tile fuzz seed {seed:#x}: {} tiles, {} cells, {} rows in {:.1}s",
        total.tiles,
        total.cells,
        total.rows,
        start.elapsed().as_secs_f64()
    );
    total
}

#[test]
fn tile_fuzz_triple_agreement_quick() {
    let stats = run_tile_fuzz(330, 0x7E45_F022_0001, 1 << 12, 1 << 16, 4);
    stats.report("tile fuzz (quick)");
    stats.assert_claimed_bounds();
    assert!(stats.families.len() == FAMILIES.len());
}

#[test]
#[ignore = "large size: about 20,000 tiles and 5 million cells"]
fn tile_fuzz_triple_agreement_large() {
    let stats = run_tile_fuzz(20_350, 0x7E45_F022_1000, 1 << 12, 1 << 18, 4);
    stats.report("tile fuzz (large)");
    stats.assert_claimed_bounds();
    assert!(
        stats.tiles >= 20_000 && stats.cells >= 5_000_000,
        "{} tiles {} cells",
        stats.tiles,
        stats.cells
    );
    // Every reachable lane shift: anchors span [1, 35], so 35 itself never occurs.
    for s in 0..=34 {
        assert!(stats.align_shifts.contains_key(&s), "lane shift {s} not exercised");
    }
}

// ==================================================================================================
// Boundary hunters
// ==================================================================================================

/// Intermediates of one cell (single row of A and B), from the AIR row fill, cross-checked
/// against the plaintext replay and the reference port.
fn cell_stats(a: &[u8], b: &[u8], label: &str) -> Stats {
    let k = a.len();
    let mut stats = Stats::default();
    let mut acc = Fp32Triple::ZERO;
    let mut e_cell = 0u64;
    let mut rows = Vec::with_capacity(k / GROUP_WIDTH);
    for j in 0..k / GROUP_WIDTH {
        let mut row = MatmulTensixColumnsView::<F>::default();
        let (out, _, binade) = fill_row_arithmetic(&mut row, &a[j * 32..j * 32 + 32], &b[j * 32..j * 32 + 32], acc);
        e_cell = e_cell.max(binade);
        acc = out;
        rows.push(row);
    }
    let word = acc.to_bits();
    assert_eq!(Tensix::cell(a, b).unwrap(), word, "{label}: plaintext");
    assert_eq!(reference_port::matmul_tensix(a, b).unwrap(), word, "{label}: reference");
    for (j, row) in rows.iter_mut().enumerate() {
        row.e_cell = F::from_canonical_u64(e_cell);
        stats.scan_row(row, &|| format!("{label} row {j}"));
    }
    stats.rows = rows.len();
    stats.cells = 1;
    stats
}

/// Greedy exact decomposition of `target` (in units of `2^unit_exp`) into single E4M3 products.
fn greedy_products(target: u64, unit_exp: i64) -> Vec<(u8, u8)> {
    // Every product value as (value in units 2^-18, code_a, code_b), largest first.
    let value18 = |code: u8| -> u64 {
        let (e, m) = (((code >> 3) & 0xF) as u64, (code & 7) as u64);
        if e == 0 { m } else { (8 + m) << (e - 1) }
    };
    let mut products: Vec<(u64, u8, u8)> = Vec::new();
    for x in 1..0x7Fu8 {
        for y in 1..0x7Fu8 {
            products.push((value18(x) * value18(y), x, y));
        }
    }
    products.sort_unstable_by_key(|p| core::cmp::Reverse(p.0));
    let mut rest = (target as u128) << (unit_exp + 18) as u32;
    let unit = 1u128 << (unit_exp + 18) as u32;
    let mut out = Vec::new();
    while rest > 0 {
        let &(value, x, y) = products
            .iter()
            .find(|p| (p.0 as u128) <= rest && (p.0 as u128).is_multiple_of(unit))
            .expect("a product fits");
        rest -= value as u128;
        out.push((x, y));
    }
    out
}

/// Places one product per step (lane 0, slot 0), then the given final steps, padding k to 32.
fn one_product_steps(products: &[(u8, u8)], tail: &[([u8; 16], [u8; 16])], sign: u8) -> (Vec<u8>, Vec<u8>) {
    let steps = products.len() + tail.len();
    let k = (16 * steps).div_ceil(32) * 32;
    let (mut a, mut b) = (vec![0u8; k], vec![0u8; k]);
    for (s, &(x, y)) in products.iter().enumerate() {
        a[16 * s] = x;
        b[16 * s] = y | sign;
    }
    for (t, (ta, tb)) in tail.iter().enumerate() {
        let s = products.len() + t;
        a[16 * s..16 * s + 16].copy_from_slice(ta);
        b[16 * s..16 * s + 16].copy_from_slice(tb);
    }
    (a, b)
}

/// Mutates a few random positions of the cell's operands.
fn mutate(a: &mut [u8], b: &mut [u8], rng: &mut SplitMix64, palette: &[u8]) {
    let k = a.len();
    for _ in 0..1 + rng.below(4) {
        let u = rng.below(k as u64) as usize;
        let pick = |rng: &mut SplitMix64| {
            if palette.is_empty() || rng.chance(200) {
                byte_uniform(rng.next())
            } else {
                palette[rng.below(palette.len() as u64) as usize] | ((rng.next() & 1) as u8) << 7
            }
        };
        match rng.below(4) {
            0 => a[u] = pick(rng),
            1 => b[u] = pick(rng),
            2 => b[u] ^= 0x80,
            _ => {
                let v = rng.below(k as u64) as usize;
                a.swap(u, v);
            }
        }
    }
}

/// Hill-climbs `objective` (larger is better) over single cells of length `k`.
#[allow(clippy::too_many_arguments)]
fn hill_climb(
    name: &str,
    k: usize,
    iterations: usize,
    seed: u64,
    palette: &[u8],
    start: Option<(Vec<u8>, Vec<u8>)>,
    objective: impl Fn(&Stats) -> Option<i64> + Sync,
    all: &mut Stats,
) -> (i64, Vec<u8>, Vec<u8>) {
    let restarts = 4u64;
    let best = (0..restarts)
        .into_par_iter()
        .map(|restart| {
            let mut rng = SplitMix64(seed ^ (restart << 40));
            let (mut a, mut b) = start.clone().unwrap_or_else(|| {
                let a = (0..k)
                    .map(|_| palette[rng.below(palette.len() as u64) as usize])
                    .collect::<Vec<u8>>();
                let b = (0..k)
                    .map(|_| palette[rng.below(palette.len() as u64) as usize])
                    .collect::<Vec<u8>>();
                (a, b)
            });
            let mut local = Stats::default();
            let mut score = {
                let s = cell_stats(&a, &b, name);
                local.merge(&s);
                objective(&s).unwrap_or(i64::MIN)
            };
            for it in 0..iterations as u64 / restarts {
                let (mut na, mut nb) = (a.clone(), b.clone());
                mutate(&mut na, &mut nb, &mut rng, palette);
                let s = cell_stats(&na, &nb, &format!("{name} restart {restart} it {it}"));
                local.merge(&s);
                let candidate = objective(&s).unwrap_or(i64::MIN);
                if candidate >= score {
                    score = candidate;
                    (a, b) = (na, nb);
                }
            }
            (score, a, b, local)
        })
        .collect::<Vec<_>>();
    let mut out = (i64::MIN, Vec::new(), Vec::new());
    for (score, a, b, local) in best {
        all.merge(&local);
        if score > out.0 {
            out = (score, a, b);
        }
    }
    out
}

fn hex(v: &[u8]) -> String {
    v.iter().map(|x| format!("{x:02x}")).collect()
}

/// Run-length summary of a code vector, for the report.
fn rle(v: &[u8]) -> String {
    let mut out = Vec::new();
    let mut i = 0;
    while i < v.len() {
        let mut j = i;
        while j < v.len() && v[j] == v[i] {
            j += 1;
        }
        out.push(if j - i > 1 {
            format!("{:02x}*{}", v[i], j - i)
        } else {
            format!("{:02x}", v[i])
        });
        i = j;
    }
    out.join(",")
}

pub(crate) fn run_bound_hunters(iterations: usize, big_k: usize) -> Stats {
    let mut all = Stats::default();
    let mut table: Vec<(String, String, i64, String)> = Vec::new();
    let mut record = |what: &str, claim: &str, value: i64, input: String| {
        println!("HUNT {what}: claimed {claim}, reached {value}; input {input}");
        table.push((what.to_string(), claim.to_string(), value, input));
    };

    // |S_L|: eight products of the largest significands (15 * 15) in one sign.
    let (mut a, mut b) = (vec![0u8; 32], vec![0u8; 32]);
    a[..8].fill(0x77);
    b[..8].fill(0xF7);
    let s = cell_stats(&a, &b, "S_L construction");
    all.merge(&s);
    record(
        "|S_L|",
        "<= 28800",
        s.max_abs_lane_sum.value.unwrap(),
        format!("a={} b={}", rle(&a), rle(&b)),
    );
    let (score, a, b) = hill_climb(
        "S_L climb",
        32,
        iterations,
        0x51,
        &[0x7E, 0x7D, 0x77, 0x76, 0x6E],
        None,
        |s| s.max_abs_lane_sum.value,
        &mut all,
    );
    record("|S_L| (climb)", "<= 28800", score, format!("a={} b={}", hex(&a), hex(&b)));

    // |V|: an accumulator at 2^15 - 2^-9 (D = 2^24 - 1 at the lanes' exponent 141), then a
    // step of sixteen 0x77 * 0x77 products (|S_L| = 28800) of the same sign.
    for sign in [0u8, 0x80] {
        let products = greedy_products((1 << 24) - 1, -9);
        let tail = [([0x77u8; 16], [0x77 | sign; 16])];
        let (a, b) = one_product_steps(&products, &tail, sign);
        let s = cell_stats(&a, &b, "V construction");
        all.merge(&s);
        record(
            "|V| and width",
            "|V| <= 488636415, width <= 29",
            s.max_abs_v.value.unwrap(),
            format!("width {:?}; k={} a={} b={}", s.max_width.value, a.len(), rle(&a), rle(&b)),
        );
    }
    let (score, a, b) = hill_climb(
        "V climb",
        64,
        iterations,
        0x52,
        &[0x7E, 0x77, 0x7D, 0x7C, 0x76, 0x6F, 0x6E, 0x66, 0x5E, 0x40, 0x38],
        None,
        |s| s.max_abs_v.value,
        &mut all,
    );
    record("|V| (climb)", "<= 488636415", score, format!("a={} b={}", hex(&a), hex(&b)));

    // R, E_CELL and X at the top: k = big_k saturated products of one sign, and alternatives.
    for (name, x, y) in [("448*448", 0x7Eu8, 0x7Eu8), ("448*-448", 0xFE, 0x7E), ("448*416", 0x7E, 0x7D)] {
        let (a, b) = (vec![x; big_k], vec![y; big_k]);
        let s = cell_stats(&a, &b, name);
        all.merge(&s);
        record(
            &format!("R, E_CELL, X ({name}, k={big_k})"),
            "R <= 254 (notes: reachable <= 160), E_CELL <= 172",
            s.max_r.value.unwrap(),
            format!(
                "E_CELL {:?}, X max {:?}, word {:#010x}",
                s.max_e_cell.value,
                s.max_x.value,
                Tensix::cell(&a, &b).unwrap()
            ),
        );
    }
    let (score, a, b) = hill_climb(
        "R max climb",
        2048,
        iterations / 4,
        0x53,
        &[0x7E, 0x7D, 0x7C, 0x76],
        Some((vec![0x7E; 2048], vec![0x7E; 2048])),
        |s| s.max_r.value,
        &mut all,
    );
    record(
        "R max (climb, k=2048)",
        "<= 254",
        score,
        format!("a={} b={}", rle(&a), rle(&b)),
    );

    // R, X at the bottom: tiny products, cancellation and a residue just below a binade.
    let tiny = [
        0x01u8, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0F, 0x10, 0x18, 0x20,
    ];
    let (score, a, b) = hill_climb(
        "R min climb",
        64,
        iterations,
        0x54,
        &tiny,
        None,
        |s| s.min_r.value.map(|r| -r),
        &mut all,
    );
    record("R min (climb)", ">= 86", -score, format!("a={} b={}", hex(&a), hex(&b)));
    let mixed = [0x01u8, 0x02, 0x03, 0x09, 0x18, 0x30, 0x38, 0x48, 0x50, 0x60, 0x7E];
    let (score, a, b) = hill_climb(
        "R min climb (wide)",
        64,
        iterations,
        0x55,
        &mixed,
        None,
        |s| s.min_r.value.map(|r| -r),
        &mut all,
    );
    record(
        "R min (climb, mixed magnitudes)",
        ">= 86",
        -score,
        format!("a={} b={}", hex(&a), hex(&b)),
    );
    let (score, a, b) = hill_climb(
        "X min climb",
        64,
        iterations,
        0x56,
        &tiny,
        None,
        |s| s.min_x.value.map(|x| -x),
        &mut all,
    );
    record("X min (climb)", "in [0, 254]", -score, format!("a={} b={}", hex(&a), hex(&b)));

    // E_CELL at the bottom of a non-zero cell: one smallest product.
    let (mut a, mut b) = (vec![0u8; 32], vec![0u8; 32]);
    a[0] = 0x01;
    b[0] = 0x81;
    let s = cell_stats(&a, &b, "E_CELL min");
    all.merge(&s);
    record(
        "E_CELL min (non-zero cell)",
        ">= 121",
        s.min_e_cell.value.unwrap(),
        format!("a={} b={}", rle(&a), rle(&b)),
    );

    let (score, a, b) = hill_climb(
        "width climb",
        64,
        iterations,
        0x57,
        &[0x7E, 0x7D, 0x76, 0x6E, 0x40, 0x01],
        None,
        |s| s.max_width.value,
        &mut all,
    );
    record("width (climb)", "<= 29", score, format!("a={} b={}", hex(&a), hex(&b)));

    // Certificate key: the largest score pair against the smallest grid of a non-zero cell.
    let lambda_max = certificate_lambda_hunt(iterations);
    let grid_min = {
        let (mut a, mut b) = (vec![0u8; 32], vec![0u8; 32]);
        a[0] = 0x01;
        b[0] = 0x01;
        let witness = S::new(1, 1, 32).generate_witness(&a, &b, &[LAMBDA_MAX; 32], &[LAMBDA_MAX; 32], false);
        let grids = &witness.fill.census.lane_grids[0];
        let certificate = 2 * LAMBDA_MAX as i64 - 128 * *grids.iter().min().unwrap() as i64 - SKIP_THRESHOLD_OFFSET as i64;
        let row: Row = row_of(&witness.columns, 0);
        all.scan_row(row.borrow(), &|| {
            "certificate construction (LAMBDA_MAX, 0x01*0x01)".to_string()
        });
        record(
            "certificate key (LAMBDA_MAX scores, smallest grid)",
            "<= 46974",
            certificate,
            format!("grids {grids:?}; a[0]=b[0]=0x01, lambdas = LAMBDA_MAX = {LAMBDA_MAX}"),
        );
        *grids.iter().min().unwrap() as i64
    };
    let honest = honest_lambda_hunt();
    record(
        "certificate key (largest in-scheme lambda, smallest grid)",
        "<= 46974",
        2 * honest.0 as i64 - 128 * grid_min - SKIP_THRESHOLD_OFFSET as i64,
        format!("lambda {} at {}; grid {grid_min}", honest.0, honest.1),
    );
    // Outside the scheme lambda() itself exceeds LAMBDA_MAX; only InputQuant's encoding cap bounds it.
    println!(
        "INFO lambda() on arbitrary BF16 inputs reaches {} ({}), above LAMBDA_MAX {LAMBDA_MAX}; certificate there {}",
        lambda_max.0,
        lambda_max.1,
        2 * lambda_max.0 as i64 - 128 * grid_min - SKIP_THRESHOLD_OFFSET as i64
    );

    println!("\nHUNT TABLE");
    for (what, claim, value, input) in &table {
        println!("| {what} | {claim} | {value} | {input} |");
    }
    all
}

/// The largest `lambda` over in-scheme scores: a sweep of `x` and `l2` at the largest normal
/// `alpha` exponents, then a hill-climb over all three BF16 inputs.
fn certificate_lambda_hunt(iterations: usize) -> (u64, String) {
    let finite = |code: u16| (code >> 7) & 0xFF != 0xFF;
    let normal = |code: u16| finite(code) && (code >> 7) & 0xFF != 0;
    let mut best = (0u64, String::new());
    let offer = |alpha: u16, x: u16, l2: u16, best: &mut (u64, String)| {
        if !(normal(alpha) && finite(x) && normal(l2)) {
            return;
        }
        let v = lambda(Device::Tensix, alpha, x, l2);
        if v > best.0 {
            *best = (v, format!("alpha={alpha:#06x} x={x:#06x} l2={l2:#06x}"));
        }
    };
    // In-scheme: the noised code alpha*x is at most 448 and l2 is the row norm of the scaled data.
    for alpha in [0x3F80u16, 0x4000, 0x4300, 0x4380, 0x43E0] {
        for x in (0..0x7F80u16).step_by(97) {
            for l2 in [0x3F80u16, 0x4380, 0x4780, 0x4B80, 0x4F80] {
                offer(alpha, x, l2, &mut best);
            }
        }
    }
    let mut rng = SplitMix64(0x1A);
    let (mut alpha, mut x, mut l2) = (0x43E0u16, 0x43E0u16, 0x4380u16);
    for _ in 0..iterations {
        let (na, nx, nl) = match rng.below(3) {
            0 => (alpha ^ (1 << rng.below(15)), x, l2),
            1 => (alpha, x ^ (1 << rng.below(15)), l2),
            _ => (alpha, x, l2 ^ (1 << rng.below(15))),
        };
        if normal(na) && finite(nx) && normal(nl) && lambda(Device::Tensix, na, nx, nl) >= lambda(Device::Tensix, alpha, x, l2) {
            (alpha, x, l2) = (na, nx, nl);
        }
        offer(alpha, x, l2, &mut best);
    }
    println!("lambda() over the whole BF16 domain reaches {} ({})", best.0, best.1);
    best
}

/// The largest `lambda` the quantizer can produce: `alpha` from `derive_row_scales`, `|x| <= linf`
/// and `linf <= l2 <= 256 linf` (k <= 2^16). Every BF16 `linf` mantissa at three magnitudes.
fn honest_lambda_hunt() -> (u64, String) {
    use crate::v4::api::quantization::Fp8E4M3Quant;
    let quant = Fp8E4M3Quant::new(Device::Tensix);
    let mut best = (0u64, String::new());
    for linf in (0x3F80u16..0x4000).chain(0x0B80..0x0C00).chain(0x7680..0x7700) {
        for l2 in (linf..linf + 8 * 128 + 1).step_by(3) {
            let Ok((alpha, _)) = quant.derive_row_scales(l2, linf, 32) else {
                continue;
            };
            for x in [linf, linf - 1, linf - 64, linf | 0x8000] {
                let v = lambda(Device::Tensix, alpha, x, l2);
                if v > best.0 {
                    best = (v, format!("linf={linf:#06x} l2={l2:#06x} x={x:#06x} alpha={alpha:#06x}"));
                }
            }
        }
    }
    println!("in-scheme lambda reaches {} ({})", best.0, best.1);
    best
}

#[test]
fn bound_hunters_quick() {
    let stats = run_bound_hunters(400, 4096);
    stats.report("bound hunters (quick)");
    stats.assert_claimed_bounds();
}

#[test]
#[ignore = "large size: k = 65536 constructions and long hill-climbs"]
fn bound_hunters_large() {
    let stats = run_bound_hunters(4_000_000, 65_536);
    stats.report("bound hunters (large)");
    stats.assert_claimed_bounds();
}

/// The witness step function against the reference port's step diagnostics on random steps,
/// including arbitrary incoming accumulators (not only those a cell can reach).
#[test]
fn step_witness_matches_reference_diagnostics() {
    let mut rng = SplitMix64(0x5732);
    for i in 0..200_000 {
        let acc = match rng.below(3) {
            0 => 0u32,
            1 => ((rng.next() as u32) & 0x807F_FFFF) | ((86 + rng.below(75) as u32) << 23),
            _ => ((rng.next() as u32) & 0x807F_FFFF) | ((1 + rng.below(200) as u32) << 23),
        };
        let family = FAMILIES[i % FAMILIES.len()];
        let (a, b) = family_tile(family, 1, 1, 32, &mut rng);
        let (a, b) = (&a[..16], &b[..16]);
        let diag = reference_port::step_diagnostics(acc, a, b).unwrap();
        assert_eq!(Tensix::step(acc, a, b).unwrap(), diag.result, "step {i}");
        let products: Vec<TensixProduct> = a.iter().zip(b).map(|(&x, &y)| TensixProduct::new(x, y)).collect();
        let lanes = [lane_witness(&products[..8]), lane_witness(&products[8..])];
        for l in 0..2 {
            assert_eq!(lanes[l].sum, diag.lanes[l].sum, "step {i} lane {l}");
            assert_eq!(lanes[l].exponent as i64, diag.lanes[l].exp, "step {i} lane {l}");
        }
        let step = step_witness(Fp32Triple::from_bits(acc), &lanes[0], &lanes[1]);
        assert_eq!(step.common_exponent as i64, diag.common_exp, "step {i}");
        // Inside the accumulator invariant the AIR's output is the replay's.
        let dst = (acc >> 23) & 0xFF;
        if dst == 0 || dst >= 86 {
            let air = if step.sum == 0 { 0 } else { step.out.to_bits() };
            if step.sum == 0 || (1..=254).contains(&step.unbounded_exponent) {
                assert_eq!(air, diag.result, "step {i} acc {acc:#010x} a {} b {}", hex(a), hex(b));
            }
        }
    }
}
