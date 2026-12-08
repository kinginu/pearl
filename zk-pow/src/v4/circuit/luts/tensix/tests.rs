//! Tensix table tests: exhaustive mirrors against a port of the reference replay, slot folding,
//! the committed layout, and the table list.

use std::collections::BTreeMap;
use std::time::Instant;

use plonky2::field::goldilocks_field::GoldilocksField;
use plonky2::field::polynomial::PolynomialValues;
use plonky2::field::types::{Field, Field64, PrimeField64};
use plonky2::plonk::config::PoseidonGoldilocksConfig;
use plonky2::util::timing::TimingTree;
use starky::config::StarkConfig;
use starky::lookup::{Column, Filter};
use starky::stark::Stark;
use starky::stark_testing::test_stark_low_degree;

use super::*;
use crate::v4::api::dtype::fp8_e4m3_to_f32;
use crate::v4::api::public_params::Device;
use crate::v4::circuit::ctl::{lut_table_idx, lut_tables};
use crate::v4::circuit::luts::ctl::LutLookup;
use crate::v4::circuit::luts::{
    LutMultiplicities, TensixAlignStark, TensixShiftStark, ctl_looked_lut_slot, generate, lut_cross_table_lookups, lut_live_rows,
    lut_num_columns, lut_precommitted_values, lut_preprocessed_data, lut_preprocessed_inputs, lut_slot_layout, lut_trace,
    num_precommitted_columns, num_slots,
};
use crate::v4::circuit::trace_padding::trace_padded_height;

type F = GoldilocksField;

const ALIGN: LutTable = LutTable::TensixAlign;
const SHIFT: LutTable = LutTable::TensixShift;

// ==================================================================================================
// Reference: literal port of the replay's operand decode and lane, independent of the row functions.
// ==================================================================================================

mod replay {
    #[derive(Clone, Copy, Default)]
    pub struct Operand {
        pub sign: u32,
        pub exp: u32,
        pub man: u32,
    }

    impl Operand {
        pub fn zero(&self) -> bool {
            self.exp == 0
        }
    }

    /// `None` for the rejected NaN bytes.
    pub fn e4m3_operand(byte: u8) -> Option<Operand> {
        if byte & 0x7F == 0x7F {
            return None;
        }
        let (s, e, m) = ((byte >> 7) as u32, ((byte >> 3) & 0xF) as u32, (byte & 7) as u32);
        let bf16 = if e != 0 {
            (s << 15) | ((e + 120) << 7) | (m << 4)
        } else if m == 0 {
            s << 15
        } else {
            let p = 31 - m.leading_zeros();
            (s << 15) | ((118 + p) << 7) | ((m - (1 << p)) << (7 - p))
        };
        Some(Operand {
            sign: bf16 >> 15,
            exp: (bf16 >> 7) & 0xFF,
            man: (bf16 & 0x7F) << 3,
        })
    }

    pub fn product(a: Operand, b: Operand) -> i64 {
        if a.zero() || b.zero() {
            0
        } else {
            ((0x10 | (a.man >> 6)) * (0x40 | (b.man >> 4))) as i64
        }
    }

    pub fn exp_sum(a: Operand, b: Operand) -> i64 {
        if a.zero() || b.zero() { 0 } else { (a.exp + b.exp) as i64 }
    }

    pub fn aligned(product: i64, shift: i64) -> i64 {
        if shift >= 16 {
            0
        } else {
            (((product << 1) >> shift) + 1) >> 1
        }
    }

    /// One lane of 8 products: `(Exp, Sum)`.
    pub fn lane_sum_of_products(a: &[Operand; 8], b: &[Operand; 8]) -> (i64, i64) {
        let max_exp_sum = (0..8).map(|i| exp_sum(a[i], b[i])).max().unwrap();
        let mut sum = 0i64;
        for i in 0..8 {
            let term = aligned(product(a[i], b[i]), max_exp_sum - exp_sum(a[i], b[i]));
            sum += if a[i].sign != b[i].sign { -term } else { term };
        }
        let exp = (max_exp_sum - 127) & 0x3FF;
        if exp == 0 || exp >= 512 { (0, 0) } else { (exp, sum) }
    }
}

fn to_u64(x: F) -> u64 {
    x.to_canonical_u64()
}

fn signed(x: i64) -> F {
    let magnitude = F::from_canonical_u64(x.unsigned_abs());
    if x < 0 { -magnitude } else { magnitude }
}

fn rejected(code: u8) -> bool {
    code & 0x7F == 0x7F
}

/// The replay's stored-exponent sum of a live product in the table's frame.
const REPLAY_EXPONENT_OFFSET: i64 = 235;

/// Positive operand pairs by stored-exponent sum, to anchor a lane at a chosen exponent.
fn anchors() -> BTreeMap<i64, (replay::Operand, replay::Operand)> {
    let mut out = BTreeMap::new();
    for a in 1..0x7Fu8 {
        for b in 1..0x7Fu8 {
            let (oa, ob) = (replay::e4m3_operand(a).unwrap(), replay::e4m3_operand(b).unwrap());
            out.entry(replay::exp_sum(oa, ob)).or_insert((oa, ob));
        }
    }
    out
}

/// Expected looked tuple values `(A, E, a, b, binade)` of one row, from the replay port alone.
fn expected_align_row(code_a: u8, code_b: u8, shift: u64, anchors: &BTreeMap<i64, (replay::Operand, replay::Operand)>) -> [F; 5] {
    let f = F::from_canonical_u64;
    let echo = [f(code_a as u64), f(code_b as u64)];
    let (Some(oa), Some(ob)) = (replay::e4m3_operand(code_a), replay::e4m3_operand(code_b)) else {
        return [F::ZERO, f(TENSIX_REJECT_EXPONENT), echo[0], echo[1], F::ZERO];
    };
    if oa.zero() || ob.zero() {
        return [F::ZERO, F::ZERO, echo[0], echo[1], F::ZERO];
    }
    let exp_sum = replay::exp_sum(oa, ob);
    let magnitude = replay::aligned(replay::product(oa, ob), shift as i64);
    let aligned = if oa.sign != ob.sign { -magnitude } else { magnitude };
    // Where a lane can realise the shift, the replay's whole lane must give the same term.
    if let Some(&(anchor_a, anchor_b)) = anchors.get(&(exp_sum + shift as i64)) {
        let zero = replay::Operand::default();
        let mut a = [zero; 8];
        let mut b = [zero; 8];
        (a[3], b[3]) = (anchor_a, anchor_b);
        let (anchor_exp, alone) = replay::lane_sum_of_products(&a, &b);
        (a[5], b[5]) = (oa, ob);
        let (exp, both) = replay::lane_sum_of_products(&a, &b);
        assert_eq!(exp, anchor_exp, "the anchor sets the lane exponent");
        assert_eq!(exp, exp_sum + shift as i64 - 127);
        assert_eq!(
            both - alone,
            aligned,
            "lane term of {code_a:#04x} {code_b:#04x} at shift {shift}"
        );
    }
    let product = f64::from(fp8_e4m3_to_f32(code_a)) * f64::from(fp8_e4m3_to_f32(code_b));
    let binade = ((product.abs().to_bits() >> 52) & 0x7FF) as i64 - 1023 + 139;
    [
        signed(aligned),
        f((exp_sum - REPLAY_EXPONENT_OFFSET) as u64),
        echo[0],
        echo[1],
        f(binade as u64),
    ]
}

fn committed(table: LutTable) -> Vec<PolynomialValues<F>> {
    lut_precommitted_values::<F>(table)
        .into_iter()
        .map(PolynomialValues::new)
        .collect()
}

// ==================================================================================================
// Table contents
// ==================================================================================================

#[test]
fn tensix_align_matches_the_replay_exhaustively() {
    let anchors = anchors();
    assert_eq!(anchors.len(), 35, "every stored-exponent sum has an anchor");
    let block = committed(ALIGN);
    let live = lut_live_rows(ALIGN);
    assert_eq!((num_slots(ALIGN), live), (TENSIX_ALIGN_SLOTS as usize, 1 << 16));
    assert_eq!(block[0].len(), live, "no padding rows");
    let (mut nonzero, mut lane_checked) = (0u64, 0u64);
    for slot in 0..num_slots(ALIGN) {
        let layout = lut_slot_layout::<F>(ALIGN, slot);
        let looked = layout.looked_columns();
        let semantic = generate::<F>(ALIGN, slot);
        for row in 0..live {
            let (code_a, code_b) = (row as u8, (row >> 8) as u8);
            let want = expected_align_row(code_a, code_b, slot as u64, &anchors);
            let got: Vec<F> = looked.iter().map(|c| c.eval_table(&block, row, &[])).collect();
            assert_eq!(to_u64(got[0]), ((slot as u64) << 16) + row as u64, "key");
            assert_eq!(got[1..], want, "committed row {code_a:#04x} {code_b:#04x} slot {slot}");
            for (value, column) in semantic.iter().enumerate() {
                assert_eq!(
                    column[row], want[value],
                    "generated value {value}, row {row:#06x} slot {slot}"
                );
            }
            nonzero += u64::from(want[0] != F::ZERO);
            lane_checked += u64::from(want[1] != F::ZERO && anchors.contains_key(&(to_u64(want[1]) as i64 + 235 + slot as i64)));
        }
    }
    // Rounding to nearest keeps a product alive through shift 12 only when it rounds up.
    println!("TENSIXALIGN: {nonzero} nonzero terms, {lane_checked} rows also checked through the replay lane");
    assert!(nonzero > 12 * 60_000 && lane_checked > 1_000_000);
    let vanished = generate::<F>(ALIGN, VANISH_SHIFT as usize);
    assert!(vanished[0].iter().all(|&a| a == F::ZERO));
    let last_kept = generate::<F>(ALIGN, VANISH_SHIFT as usize - 1);
    assert!(last_kept[0].contains(&F::ONE) && last_kept[0].iter().all(|&a| a == F::ZERO || a == F::ONE || a == -F::ONE));
}

#[test]
fn tensix_align_special_operands() {
    let row = |a: u8, b: u8, s: u64| tensix_align_row(a, b, s);
    // Zeros of either sign: the zero sentinel in every slot.
    for (a, b) in [(0x00, 0x38), (0x80, 0x38), (0x38, 0x00), (0x80, 0x80), (0x00, 0x01)] {
        for s in 0..TENSIX_ALIGN_SLOTS {
            assert_eq!(row(a, b, s), (0, 0, a as u64, b as u64, 0));
        }
    }
    // Subnormals are normalised: 2^-9 * 2^-9 is the smallest product, 448 * 448 the largest.
    // The largest significand product is 15 * 15.
    assert_eq!(row(0x01, 0x01, 0), (1024, 1, 1, 1, 121));
    assert_eq!(row(0x7E, 0x7E, 0), (3136, 35, 0x7E, 0x7E, 156));
    assert_eq!(row(0x7E, 0xFE, 0), (-3136, 35, 0x7E, 0xFE, 156));
    assert_eq!(row(0x77, 0x77, 0), (3600, 33, 0x77, 0x77, 154));
    assert_eq!(row(0x03, 0x05, 0).0, 16 * 12 * 10);
    // Half-way magnitudes round away from zero on both signs; from shift 13 everything vanishes.
    assert_eq!(row(0x39, 0x39, 5).0, 41);
    assert_eq!(row(0x39, 0xB9, 5).0, -41);
    assert_eq!((row(0x7E, 0x7E, 12).0, row(0x7E, 0x7E, 13).0), (1, 0));
    assert_eq!(row(0x38, 0x38, 12).0, 0);
}

#[test]
fn rejected_codes_have_unbindable_rows() {
    let block = committed(ALIGN);
    for slot in 0..num_slots(ALIGN) {
        let looked = lut_slot_layout::<F>(ALIGN, slot).looked_columns();
        let mut count = 0;
        for row in 0..lut_live_rows(ALIGN) {
            let exponent = to_u64(looked[2].eval_table(&block, row, &[]));
            if rejected(row as u8) || rejected((row >> 8) as u8) {
                count += 1;
                // A binding instance needs this anchor, which its 16-bit range check excludes.
                let anchor = exponent + slot as u64;
                assert!(anchor > 1 << 16, "row {row:#06x} slot {slot} is bindable");
                assert_eq!(looked[1].eval_table(&block, row, &[]), F::ZERO);
            } else {
                assert!(exponent <= 35, "row {row:#06x} slot {slot}");
            }
        }
        assert_eq!(count, 4 * 256 - 4);
    }
    assert_eq!(tensix_align_row(0x7F, 0x38, 0), (0, TENSIX_REJECT_EXPONENT, 0x7F, 0x38, 0));
    assert_eq!(tensix_align_row(0x00, 0xFF, 35), (0, TENSIX_REJECT_EXPONENT, 0x00, 0xFF, 0));
}

#[test]
fn tensix_shift_matches_its_closed_form() {
    let block = committed(SHIFT);
    let looked = lut_slot_layout::<F>(SHIFT, 0).looked_columns();
    assert_eq!((num_slots(SHIFT), lut_live_rows(SHIFT), looked.len()), (1, 256, 2));
    assert_eq!(block[0].len(), 1 << 10);
    let mut entries = std::collections::BTreeSet::new();
    for row in 0..block[0].len() {
        let key = to_u64(looked[0].eval_table(&block, row, &[]));
        let value = to_u64(looked[1].eval_table(&block, row, &[]));
        // Padding repeats the last live entry.
        assert_eq!(key, row.min(255) as u64);
        let mut power = 1u64;
        for _ in 0..key.min(29) {
            power *= 2;
        }
        assert_eq!(value, power, "key {key}");
        entries.insert((key, value));
    }
    assert_eq!(entries.len(), 256);
    assert_eq!(generate::<F>(SHIFT, 0)[0].len(), 256);
    for key in [256, 1 << 16, F::ORDER - 1] {
        assert!(
            LutMultiplicities::resolve(SHIFT, &[key], &[]).is_err(),
            "negative or oversized shift {key}"
        );
    }
}

// ==================================================================================================
// Folding, layout, AIR
// ==================================================================================================

#[test]
fn slot_folding_round_trips() {
    let block = committed(ALIGN);
    for slot in 0..num_slots(ALIGN) {
        let layout = lut_slot_layout::<F>(ALIGN, slot);
        assert_eq!(layout.key_offset, (slot as u64) << 16);
        assert_eq!(layout.multiplicity_column, num_precommitted_columns(ALIGN) + slot);
        let key = &layout.looked_columns()[0];
        for row in 0..lut_live_rows(ALIGN) {
            let folded = to_u64(key.eval_table(&block, row, &[]));
            assert_eq!(folded, (row as u64) | ((slot as u64) << 16));
            assert_eq!(LutMultiplicities::resolve(ALIGN, &[folded], &[]), Ok((slot, row)));
        }
    }
    // Negative lane shifts wrap to huge keys and must address no slot.
    for key in [36 << 16, (36 << 16) + 0x1234, F::ORDER - (1 << 16), u64::MAX] {
        assert!(LutMultiplicities::resolve(ALIGN, &[key], &[]).is_err(), "key {key:#x}");
    }

    // Counts land in the slot's own column of the assembled trace, at the folded row.
    let tables = tensix_lut_tables();
    let mut mults = LutMultiplicities::new(&tables);
    mults.add(ALIGN, &[(35 << 16) + 0xFE7E], &[], 3).unwrap();
    mults.add(ALIGN, &[0x3838], &[], 2).unwrap();
    mults.add(ALIGN, &[(12 << 16) + 0x3838], &[], 1).unwrap();
    mults.add(SHIFT, &[255], &[], 7).unwrap();
    assert!(mults.add(ALIGN, &[36 << 16], &[], 1).is_err());
    assert!(mults.add(SHIFT, &[256], &[], 1).is_err());
    assert_eq!((mults.table_total(ALIGN), mults.table_total(SHIFT)), (6, 7));
    let trace = lut_trace::<F>(ALIGN, mults.table_columns(ALIGN));
    assert_eq!(trace.len(), lut_num_columns(ALIGN));
    for (slot, row, count) in [(35usize, 0xFE7Eusize, 3u64), (0, 0x3838, 2), (12, 0x3838, 1), (1, 0x3838, 0)] {
        let layout = lut_slot_layout::<F>(ALIGN, slot);
        assert_eq!(to_u64(trace[layout.multiplicity_column].values[row]), count);
    }
    let total: u64 = trace[num_precommitted_columns(ALIGN)..]
        .iter()
        .flat_map(|c| &c.values)
        .map(|&x| to_u64(x))
        .sum();
    assert_eq!(total, 6);
    let shift_trace = lut_trace::<F>(SHIFT, mults.table_columns(SHIFT));
    let layout = lut_slot_layout::<F>(SHIFT, 0);
    assert_eq!(to_u64(shift_trace[layout.multiplicity_column].values[255]), 7);
    assert!(
        shift_trace[layout.multiplicity_column].values[256..]
            .iter()
            .all(|&m| m == F::ZERO)
    );
}

#[test]
fn stored_window_serves_every_slot() {
    // Slots below the window are exact multiples, slots past it are zero; the shared decode
    // columns do not depend on the slot.
    let slot0 = generate::<F>(ALIGN, 0);
    let base = generate::<F>(ALIGN, 4);
    for slot in 0..4 {
        let scale = F::from_canonical_u64(1 << (4 - slot));
        let exact = generate::<F>(ALIGN, slot);
        assert!(exact[0].iter().zip(&base[0]).all(|(&a, &b)| a == b * scale));
    }
    for slot in 1..num_slots(ALIGN) {
        let other = generate::<F>(ALIGN, slot);
        for value in 1..5 {
            assert_eq!(slot0[value], other[value], "shared column {value} differs at slot {slot}");
        }
        if slot >= 13 {
            assert!(other[0].iter().all(|&a| a == F::ZERO));
        }
    }
    assert_eq!((num_precommitted_columns(ALIGN), lut_num_columns(ALIGN)), (13, 49));
    assert_eq!((num_precommitted_columns(SHIFT), lut_num_columns(SHIFT)), (2, 3));
}

#[test]
fn tensix_lut_starks_have_the_table_widths_and_low_degree() {
    type C = PoseidonGoldilocksConfig;
    assert_eq!(<TensixAlignStark<F, 2> as Stark<F, 2>>::COLUMNS, 49);
    assert_eq!(<TensixShiftStark<F, 2> as Stark<F, 2>>::COLUMNS, 3);
    let align = TensixAlignStark::<F, 2>::new(ALIGN);
    let shift = TensixShiftStark::<F, 2>::new(SHIFT);
    assert!(align.requires_ctls() && align.lookups().is_empty());
    assert!(shift.requires_ctls() && shift.lookups().is_empty());
    test_stark_low_degree::<F, _, 2>(align).unwrap();
    test_stark_low_degree::<F, _, 2>(shift).unwrap();
    starky::stark_testing::test_stark_circuit_constraints::<F, C, _, 2>(align).unwrap();
    starky::stark_testing::test_stark_circuit_constraints::<F, C, _, 2>(shift).unwrap();
    for table in tensix_lut_tables() {
        let _ = crate::v4::circuit::luts::stark::boxed_lut_stark::<F, 2>(table);
    }
}

// ==================================================================================================
// Table list
// ==================================================================================================

#[test]
fn tensix_table_list_is_consistent() {
    let tables = tensix_lut_tables();
    assert_eq!(tables.len(), NUM_TENSIX_LUT_TABLES);
    assert_eq!(NUM_TENSIX_ALL_TABLES, NUM_TABLES + NUM_TENSIX_LUT_TABLES);
    let unique: std::collections::BTreeSet<_> = tables.iter().collect();
    assert_eq!(unique.len(), tables.len());

    // B200's positions with the matmul tables swapped, H100's downscale threshold table.
    let b200 = lut_tables(Device::B200);
    let h100 = lut_tables(Device::H100);
    assert_eq!(tables.len(), b200.len());
    for (position, (&tensix, &other)) in tables.iter().zip(&b200).enumerate() {
        let expected = match other {
            LutTable::B200Align => ALIGN,
            LutTable::Pow2Gb => SHIFT,
            LutTable::DownscaleThreshold => LutTable::DownscaleThresholdH100,
            shared => shared,
        };
        assert_eq!(tensix, expected, "position {position}");
    }
    // Against H100: its three matmul tables out, the three Tensix matmul tables in.
    let extra: Vec<_> = tables.iter().filter(|t| !h100.contains(t)).copied().collect();
    let missing: Vec<_> = h100.iter().filter(|t| !tables.contains(t)).copied().collect();
    assert_eq!(extra, [ALIGN, SHIFT, LutTable::Width32]);
    assert_eq!(missing, [LutTable::ProdAlign15, LutTable::WidthNorm, LutTable::Pow2G]);
    assert!(TENSIX_MATMUL_LUT_TABLES.iter().all(|t| tables.contains(t)));
    let positions: Vec<_> = TENSIX_MATMUL_LUT_TABLES
        .iter()
        .map(|t| tables.iter().position(|x| x == t).unwrap())
        .collect();
    assert!(positions.windows(2).all(|w| w[0] < w[1]));

    // Heights: the prefix descends and matches B200's except for the wider shift table.
    let height = |t: LutTable| trace_padded_height(lut_live_rows(t));
    let heights: Vec<usize> = tables.iter().map(|&t| height(t)).collect();
    assert!(heights[..16].windows(2).all(|w| w[0] >= w[1]), "{heights:?}");
    assert_eq!(&heights[16..], &[1 << 10, 1 << 16, 1 << 16]);
    let differing: Vec<_> = (0..tables.len()).filter(|&i| heights[i] != height(b200[i])).collect();
    assert_eq!(differing, [13]);
    assert_eq!(
        (height(SHIFT), height(LutTable::Pow2Gb), height(ALIGN)),
        (1 << 10, 1 << 7, 1 << 16)
    );
    assert_eq!(heights.iter().max(), Some(&(1 << 17)));

    // Every slot's looked half constructs at its batch position.
    for (i, &table) in tables.iter().enumerate() {
        for slot in 0..num_slots(table) {
            let _ = ctl_looked_lut_slot::<F>(lut_table_idx(i), table, slot);
        }
    }
}

fn dummy_lookup(table: LutTable) -> LutLookup<F> {
    let layout = lut_slot_layout::<F>(table, 0);
    LutLookup {
        table,
        keys: (0..layout.key_columns.len()).map(Column::single).collect(),
        values: (0..layout.value_columns.len()).map(|v| Column::single(2 + v)).collect(),
        filter: Filter::default(),
    }
}

#[test]
fn tensix_lut_channels_assemble() {
    let tables = tensix_lut_tables();
    let inventories = [(3, tables.iter().map(|&t| dummy_lookup(t)).collect::<Vec<_>>())];
    let ctls = lut_cross_table_lookups::<F>(&tables, &inventories);
    assert_eq!(ctls.len(), NUM_TENSIX_LUT_TABLES);
}

#[test]
fn tensix_tables_take_their_batch_positions() {
    let positions: Vec<usize> = (NUM_TABLES..NUM_TENSIX_ALL_TABLES).collect();
    let tables = tensix_lut_tables();
    let (values, columns) = lut_preprocessed_inputs::<F>(NUM_TENSIX_ALL_TABLES, &positions, &tables);
    assert_eq!((values.len(), columns.len()), (NUM_TENSIX_ALL_TABLES, NUM_TENSIX_ALL_TABLES));
    for t in 0..NUM_TABLES {
        assert!(values[t].is_empty() && columns[t].is_empty());
    }
    for (i, &table) in tables.iter().enumerate() {
        let (vals, cols) = (&values[NUM_TABLES + i], &columns[NUM_TABLES + i]);
        assert_eq!(cols, &(0..num_precommitted_columns(table)).collect::<Vec<_>>());
        assert!(vals.iter().all(|v| v.len() == trace_padded_height(lut_live_rows(table))));
    }
    // Committed area against B200's: one more alignment column, a taller shift table, and a
    // threshold table three columns narrower at its padded height.
    let area = |tables: &[LutTable]| -> usize {
        tables
            .iter()
            .map(|&t| num_precommitted_columns(t) * trace_padded_height(lut_live_rows(t)))
            .sum()
    };
    let (tensix, b200) = (area(&tables), area(&lut_tables(Device::B200)));
    println!(
        "precommitted field elements: Tensix {tensix}, B200 {b200}, H100 {}",
        area(&lut_tables(Device::H100))
    );
    assert_eq!(
        tensix as i64 - b200 as i64,
        (1 << 16) + 2 * ((1 << 10) - (1 << 7)) - 3 * (1 << 16)
    );
}

/// Builds the setup commitment of the Tensix table list and reports the costs.
/// Run with `cargo test --release --lib -- --ignored --nocapture tensix_lut_precommitment`.
#[test]
#[ignore = "heavy: full LDE + Merkle commitment of every Tensix LUT table; run in release"]
fn tensix_lut_precommitment_commits_all_tables_once() {
    let start = Instant::now();
    let semantic: usize = (0..num_slots(ALIGN)).map(|slot| generate::<F>(ALIGN, slot)[0].len()).sum();
    println!("TENSIXALIGN generate, all {} rows: {:?}", semantic, start.elapsed());
    for table in [ALIGN, SHIFT, LutTable::B200Align] {
        let start = Instant::now();
        let block = lut_precommitted_values::<F>(table);
        println!(
            "{table:?} precommitted block {}x{}: {:?}",
            block.len(),
            block[0].len(),
            start.elapsed()
        );
    }

    let config = StarkConfig::standard_fast_config();
    let positions: Vec<usize> = (NUM_TABLES..NUM_TENSIX_ALL_TABLES).collect();
    for (name, tables) in [("Tensix", tensix_lut_tables()), ("B200", lut_tables(Device::B200))] {
        let start = Instant::now();
        let data = lut_preprocessed_data::<F, PoseidonGoldilocksConfig, 2>(
            NUM_TENSIX_ALL_TABLES,
            &positions,
            &tables,
            &config,
            &mut TimingTree::default(),
        );
        println!("{name} setup commitment: {:?}", start.elapsed());
        for (i, &table) in tables.iter().enumerate() {
            assert_eq!(
                data.columns_per_table[NUM_TABLES + i],
                (0..num_precommitted_columns(table)).collect::<Vec<_>>()
            );
        }
        let verifier_view = data.verifier_data();
        assert_eq!(verifier_view.cap, data.cap(), "the consensus cap round-trips");
    }
}

// ==================================================================================================
// Consensus pins
// ==================================================================================================

/// Pins the committed contents of both Tensix tables, which a pinned Tensix setup commits to.
/// The table order is pinned by `tensix_table_list_is_consistent`.
#[test]
fn tensix_committed_table_contents_are_pinned() {
    use sha2::{Digest, Sha256};

    let digest = |table: LutTable| {
        let mut hasher = Sha256::new();
        for column in lut_precommitted_values::<F>(table) {
            hasher.update((column.len() as u64).to_le_bytes());
            for value in column {
                hasher.update(value.to_canonical_u64().to_le_bytes());
            }
        }
        format!("{:x}", hasher.finalize())
    };
    assert_eq!(
        digest(ALIGN),
        "8944c49f62cd3f4a902e7f75d210e76000988c6dde34b1b92a88259b9149789f"
    );
    assert_eq!(
        digest(SHIFT),
        "24b16083731bebca50e03f8a8861cbd6692ce364b22dc690c0686fca369ec822"
    );
}
