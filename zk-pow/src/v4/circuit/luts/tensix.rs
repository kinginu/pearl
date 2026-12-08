//! The Tensix (`MatMul_TENSIX`) lookup tables: row functions and the device's table list.
//!
//! `TensixAlign` and `TensixShift` are generated from the row functions below, which the Tensix
//! matmul AIR's witness generation shares, so the tables and its traces cannot drift apart.
//!
//! # Rejected operand codes
//!
//! The model rejects the E4M3 NaN codes instead of giving them a value. Their `TensixAlign`
//! rows therefore hold [`TENSIX_REJECT_EXPONENT`] as the product exponent, in every slot. A
//! lookup bound to such a row needs `anchor = TENSIX_REJECT_EXPONENT + shift`, which the
//! AIR's 16-bit range check of `anchor - live` excludes: the rows are committed but no
//! instance can bind them.

use super::LutTable;
use super::columns::num_slots;
use crate::v4::circuit::ctl::NUM_TABLES;

/// `PRODUCT_EXPONENT = Ea + Eb + 19`, so live products span `[1, 35]` and 0 is the sentinel.
pub(crate) const PRODUCT_EXPONENT_BIAS: i64 = 19;
/// A lane shift of 13 or more rounds every product to zero (`P < 2^12`).
pub(crate) const VANISH_SHIFT: u64 = 13;
/// `TensixShift` cap: every shifted term is below `2^28`, so shifts from 29 round to 0.
pub(crate) const SHIFT_CAP: u64 = 29;
/// Census binade bias, shared with H100/B200: `binade = floor(log2 |x|) + 139`.
pub(crate) const BINADE_BIAS: u64 = 139;
/// Number of `TensixAlign` slots: one per lane shift in `[0, 35]`.
pub(crate) const TENSIX_ALIGN_SLOTS: u64 = num_slots(LutTable::TensixAlign) as u64;
/// Product exponent of the rejected-code rows; above every 16-bit lane anchor (module docs).
pub(crate) const TENSIX_REJECT_EXPONENT: u64 = 1 << 32;
const _: () = assert!(TENSIX_REJECT_EXPONENT > 1 << 16);

/// Whether `code` is an E4M3 NaN byte, which the model rejects.
pub(crate) const fn is_rejected_code(code: u8) -> bool {
    code & 0x7F == 0x7F
}

/// E4M3 byte to `(sign, q, E)` with `q in [8, 15]`, or `None` for a zero. Rejected codes
/// decode literally here; only [`tensix_align_row`] gives them their unbindable rows.
pub(crate) fn decode_e4m3(code: u8) -> Option<(bool, u64, i64)> {
    let sign = code >> 7 == 1;
    let e = ((code >> 3) & 0xF) as i64;
    let m = (code & 7) as u64;
    match (e, m) {
        (0, 0) => None,
        (0, _) => {
            let p = 63 - m.leading_zeros() as i64;
            Some((sign, m << (3 - p), p - 9))
        }
        _ => Some((sign, 8 + m, e - 7)),
    }
}

pub(crate) fn bit_length(x: u64) -> u64 {
    (64 - x.leading_zeros()) as u64
}

/// One exact product in the AIR frame; also the `TensixAlign` row function's decode.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TensixProduct {
    /// `16 * qa * qb`, 0 for a zero product.
    pub(crate) p: u64,
    pub(crate) sign: bool,
    /// `Ea + Eb + 19 in [1, 35]`, 0 for a zero product.
    pub(crate) exponent: u64,
    /// `floor(log2 |product|) + 139 in [121, 156]`, 0 for a zero product.
    pub(crate) binade: u64,
}

impl TensixProduct {
    pub(crate) fn new(code_a: u8, code_b: u8) -> Self {
        match (decode_e4m3(code_a), decode_e4m3(code_b)) {
            (Some((sa, qa, ea)), Some((sb, qb, eb))) => {
                let qq = qa * qb;
                let t = ea + eb;
                Self {
                    p: 16 * qq,
                    sign: sa != sb,
                    exponent: (t + PRODUCT_EXPONENT_BIAS) as u64,
                    // |product| = qq * 2^(T-6), and qq has 7 or 8 bits.
                    binade: (t + bit_length(qq) as i64 - 7 + BINADE_BIAS as i64) as u64,
                }
            }
            _ => Self::default(),
        }
    }

    /// Signed `A_j` at lane shift `shift`: magnitude rounded half up, zero from shift 13.
    pub(crate) fn aligned(&self, shift: u64) -> i64 {
        let mag = match shift {
            0 => self.p,
            s if s >= VANISH_SHIFT => 0,
            s => (self.p + (1 << (s - 1))) >> s,
        } as i64;
        if self.sign { -mag } else { mag }
    }
}

/// `TensixAlign` row: key `(code_a, code_b, shift)`, values
/// `(A, PRODUCT_EXPONENT, code_a, code_b, BINADE)`. Shifts span `[0, 35]` (36 slots).
pub(crate) fn tensix_align_row(code_a: u8, code_b: u8, shift: u64) -> (i64, u64, u64, u64, u64) {
    debug_assert!(shift < TENSIX_ALIGN_SLOTS);
    if is_rejected_code(code_a) || is_rejected_code(code_b) {
        return (0, TENSIX_REJECT_EXPONENT, code_a as u64, code_b as u64, 0);
    }
    let product = TensixProduct::new(code_a, code_b);
    (
        product.aligned(shift),
        product.exponent,
        code_a as u64,
        code_b as u64,
        product.binade,
    )
}

/// `TensixShift` row: key `d in [0, 255]`, value `2^min(d, 29)`.
pub(crate) fn tensix_shift_power(d: u64) -> u64 {
    1 << d.min(SHIFT_CAP)
}

/// Number of committed LUT tables of a Tensix proof.
pub const NUM_TENSIX_LUT_TABLES: usize = 19;
/// Total tables of a Tensix batch: the six main tables, then the LUTs.
pub const NUM_TENSIX_ALL_TABLES: usize = NUM_TABLES + NUM_TENSIX_LUT_TABLES;

/// The Tensix LUT tables in canonical batch order: B200's order with its alignment and carry
/// tables replaced by the Tensix ones, and H100's downscale threshold table.
pub fn tensix_lut_tables() -> Vec<LutTable> {
    vec![
        LutTable::RneRnd,
        LutTable::Log16,
        LutTable::Range16,
        LutTable::Bytes2,
        LutTable::Xor8,
        LutTable::Qcast,
        LutTable::Div448,
        LutTable::TensixAlign,
        LutTable::Width16,
        LutTable::Pair128,
        LutTable::Clamp22,
        LutTable::Int8Dec,
        LutTable::ExpInfo,
        LutTable::TensixShift,
        LutTable::Pow2D,
        LutTable::Width32,
        LutTable::Fp32Tools,
        LutTable::DownscaleThresholdH100,
        LutTable::DownscaleRewrite,
    ]
}

/// The tables the Tensix matmul AIR itself reads, in [`tensix_lut_tables`] order.
#[cfg(test)]
pub(crate) const TENSIX_MATMUL_LUT_TABLES: [LutTable; 5] = [
    LutTable::Range16,
    LutTable::Bytes2,
    LutTable::TensixAlign,
    LutTable::TensixShift,
    LutTable::Width32,
];

#[cfg(test)]
mod tests;
