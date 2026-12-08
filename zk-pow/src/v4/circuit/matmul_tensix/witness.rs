//! Production trace fill for the Tensix matmul AIR.
//!
//! [`MatmulStarkTensix::generate_columns`] has the shape of the H100 direct fill: the trace is
//! written column-major into caller-owned zeroed buffers, one parallel job per cell, and the
//! cell results come out of the same replay. [`MatmulStarkTensix::fill_columns`] additionally
//! returns the census outputs and, on request, the multiplicity of every committed-table
//! lookup of the trace. Rows are built in per-worker scratch that is reused across cells.
//!
//! The row arithmetic is `super::stark`'s; `generate_trace` stays the row-major reference and
//! the two are compared cell for cell in `super::prove_tests`.

use core::borrow::{Borrow, BorrowMut};
use std::sync::Mutex;

use plonky2::field::extension::Extendable;
use plonky2::hash::hash_types::RichField;
use plonky2_maybe_rayon::{IndexedParallelIterator, MaybeIntoParIter, MaybeParChunksMut, MaybeParIterMut, ParallelIterator};

use super::columns::{
    GROUP_WIDTH, LANES_PER_ROW, MatmulTensixColumnsView, NUM_MATMUL_PUBLIC_INPUTS, NUM_MATMUL_TENSIX_COLUMNS, STEPS_PER_ROW,
    TermView, lane_of,
};
use super::stark::{
    Fp32Triple, LANE_ANCHOR_GRID_OFFSET, LANE_EXPONENT_OFFSET, MAX_OUT_EXPONENT, MatmulStarkTensix, OUTPUT_BINADE_OFFSET,
    TENSIX_ALIGN_SLOTS, fill_row_arithmetic,
};
use crate::v4::circuit::unpredictability::{SKIP_THRESHOLD_OFFSET, skip};
use crate::v4::circuit::utils::witness::DisjointColumnWriter;

type Row<F> = [F; NUM_MATMUL_TENSIX_COLUMNS];

/// Multiplicity of every key the trace looks up, per committed table. Padding rows included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TensixLookupCounts {
    /// TENSIXALIGN, indexed by the key `code_a + 2^8 code_b + 2^16 shift`.
    pub tensix_align: Vec<u64>,
    /// TENSIXSHIFT, indexed by the key.
    pub tensix_shift: Vec<u64>,
    /// WIDTH32, indexed by the key (entry 0 is unused).
    pub width32: Vec<u64>,
    /// BYTES2, indexed by `key_0 + 2^8 key_1`.
    pub bytes2: Vec<u64>,
    /// RANGE16, indexed by the key.
    pub range16: Vec<u64>,
    /// Lookups whose key is outside its table; 0 for every trace this module generates.
    pub out_of_domain: u64,
}

impl Default for TensixLookupCounts {
    fn default() -> Self {
        Self {
            tensix_align: vec![0; (TENSIX_ALIGN_SLOTS as usize) << 16],
            tensix_shift: vec![0; 256],
            width32: vec![0; 33],
            bytes2: vec![0; 1 << 16],
            range16: vec![0; 1 << 16],
            out_of_domain: 0,
        }
    }
}

fn bump(table: &mut [u64], out_of_domain: &mut u64, key: u64, weight: u64) {
    match table.get_mut(key as usize) {
        Some(slot) => *slot += weight,
        None => *out_of_domain += weight,
    }
}

impl TensixLookupCounts {
    /// Total number of lookup instances counted.
    pub fn total(&self) -> u64 {
        [
            &self.tensix_align,
            &self.tensix_shift,
            &self.width32,
            &self.bytes2,
            &self.range16,
        ]
        .into_iter()
        .flatten()
        .sum::<u64>()
            + self.out_of_domain
    }

    fn merge(&mut self, other: &Self) {
        for (dst, src) in [
            (&mut self.tensix_align, &other.tensix_align),
            (&mut self.tensix_shift, &other.tensix_shift),
            (&mut self.width32, &other.width32),
            (&mut self.bytes2, &other.bytes2),
            (&mut self.range16, &other.range16),
        ] {
            for (d, s) in dst.iter_mut().zip(src) {
                *d += s;
            }
        }
        self.out_of_domain += other.out_of_domain;
    }

    fn range16(&mut self, key: u64, weight: u64) {
        bump(&mut self.range16, &mut self.out_of_domain, key, weight);
    }

    fn term<F: RichField>(&mut self, t: &TermView<F>, weight: u64) {
        let v = |x: F| x.to_canonical_u64();
        self.range16(v(t.value_lo), weight);
        self.range16(v(t.value_hi) << 3, weight);
        self.range16(v(t.remainder_lo), weight);
        self.range16(v(t.remainder_hi) << 2, weight);
        self.range16(v(t.remainder_bound_lo), weight);
        self.range16(v(t.remainder_bound_hi) << 2, weight);
    }

    /// Adds `weight` copies of one row's lookups: the native form of
    /// `super::ctl::matmul_tensix_lut_lookups`. A negative key wraps and counts as out of domain.
    pub(crate) fn count_row<F: RichField>(&mut self, row: &MatmulTensixColumnsView<F>, weight: u64) {
        let v = |x: F| x.to_canonical_u64();
        let e_cell = v(row.e_cell);

        for i in 0..GROUP_WIDTH {
            let shift = v(row.lanes[lane_of(i)].anchor).wrapping_sub(v(row.product_exponents[i]));
            let key = if shift < TENSIX_ALIGN_SLOTS {
                v(row.operand_codes_a[i]) | (v(row.operand_codes_b[i]) << 8) | (shift << 16)
            } else {
                u64::MAX
            };
            bump(&mut self.tensix_align, &mut self.out_of_domain, key, weight);
        }
        for pair in row.product_binades.chunks(2) {
            let keys = [e_cell.wrapping_sub(v(pair[0])), e_cell.wrapping_sub(v(pair[1]))];
            let key = if keys[0] < 256 && keys[1] < 256 {
                keys[0] | (keys[1] << 8)
            } else {
                u64::MAX
            };
            bump(&mut self.bytes2, &mut self.out_of_domain, key, weight);
        }

        for l in 0..LANES_PER_ROW {
            let lane = &row.lanes[l];
            let (anchor, live, grid) = (v(lane.anchor), v(lane.live), v(lane.grid));
            let common = v(row.steps[l / 2].common_exponent);
            self.range16(anchor.wrapping_sub(live), weight);
            let shift_key = common.wrapping_sub(anchor + LANE_EXPONENT_OFFSET * live);
            bump(&mut self.tensix_shift, &mut self.out_of_domain, shift_key, weight);
            self.term(&row.lane_terms[l], weight);
            self.range16(grid.wrapping_sub(e_cell), weight);
            self.range16(grid.wrapping_sub(anchor + LANE_ANCHOR_GRID_OFFSET * live), weight);
        }

        for s in 0..STEPS_PER_ROW {
            let st = &row.steps[s];
            let de = if s == 0 {
                v(row.acc_in_exponent)
            } else {
                v(row.steps[0].out_exponent)
            };
            let shift_key = v(st.common_exponent).wrapping_sub(de);
            bump(&mut self.tensix_shift, &mut self.out_of_domain, shift_key, weight);
            self.term(&st.acc_term, weight);
            let out_exponent = v(st.out_exponent);
            self.range16(v(st.normalized_lo), weight);
            self.range16(v(st.normalized_hi), weight);
            self.range16(v(st.normalized_remainder), weight);
            self.range16(MAX_OUT_EXPONENT.wrapping_sub(out_exponent), weight);
            if st.sum_is_zero == F::ZERO {
                // Key 0 is outside WIDTH32's domain although the count vector has a slot for it.
                let width = v(st.sum_width);
                let width_key = if width == 0 { u64::MAX } else { width };
                bump(&mut self.width32, &mut self.out_of_domain, width_key, weight);
                self.range16((v(st.normalized_hi) << 9).wrapping_sub(128 << 9), weight);
                let trunc = v(st.truncation_power);
                self.range16(trunc.wrapping_sub(1 + v(st.normalized_remainder)), weight);
                self.range16(v(st.round_slack), weight);
                self.range16(e_cell.wrapping_sub(out_exponent + OUTPUT_BINADE_OFFSET), weight);
            }
        }

        self.range16(v(row.cell_result_f32_lo), weight);
        self.range16(v(row.cell_result_f32_hi), weight);

        if row.cell_nonzero == F::ONE {
            for i in 0..GROUP_WIDTH {
                if row.skip_flag[i] == F::ZERO {
                    let score = v(row.lambda_a[i]) + v(row.lambda_b[i]);
                    let threshold = 128 * v(row.lanes[lane_of(i)].grid) + SKIP_THRESHOLD_OFFSET;
                    self.range16(score.wrapping_sub(threshold), weight);
                }
            }
        }
    }
}

/// The census outputs of one trace, as the policy consumers read them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TensixCensus {
    /// `E_CELL = e(M) + 139` per cell, 0 for a jointly-zero cell.
    pub e_cell: Vec<u16>,
    /// `E_GRID_L` of the four lanes of every live row, rows in trace order.
    pub lane_grids: Vec<[u16; LANES_PER_ROW]>,
    /// Skip flags of every live row: bit `i` is product `i` of the row.
    pub skip_masks: Vec<u32>,
    /// Skipped summands per cell.
    pub cell_skips: Vec<u64>,
}

/// Everything the fill returns besides the trace columns.
#[derive(Clone, Debug, Default)]
pub struct TensixFill {
    /// FP32 bit pattern of every cell, row-major `h x w`.
    pub cell_words: Vec<u32>,
    pub census: TensixCensus,
    /// Present iff the fill was asked to count lookups.
    pub lookups: Option<TensixLookupCounts>,
}

/// A complete standalone witness: columns padded to the supported height, and the fill outputs.
#[derive(Clone, Debug)]
pub struct TensixWitness<F> {
    pub columns: Vec<Vec<F>>,
    pub public_inputs: [F; NUM_MATMUL_PUBLIC_INPUTS],
    pub fill: TensixFill,
}

/// Per-worker scratch, reused across the cells a worker fills.
struct Worker<F> {
    rows: Vec<Row<F>>,
    anchors: Vec<[u64; LANES_PER_ROW]>,
    counts: Option<TensixLookupCounts>,
}

impl<F: RichField> Worker<F> {
    fn new(rows_per_cell: usize, count_lookups: bool) -> Self {
        Self {
            rows: vec![[F::ZERO; NUM_MATMUL_TENSIX_COLUMNS]; rows_per_cell],
            anchors: vec![[0; LANES_PER_ROW]; rows_per_cell],
            counts: count_lookups.then(TensixLookupCounts::default),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct CellOut {
    word: u32,
    skips: u64,
    e_cell: u16,
}

fn inverse_or_zero<F: RichField>(x: F) -> F {
    x.try_inverse().unwrap_or(F::ZERO)
}

impl<F: RichField + Extendable<D>, const D: usize> MatmulStarkTensix<F, D> {
    /// The H100 direct-fill signature: writes the trace into `cols` and returns
    /// `(cell_words, cell_skips)`. Operand layouts are `generate_trace`'s.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn generate_columns(
        &self,
        a_codes: &[u8],
        b_codes: &[u8],
        a_lambdas: &[u64],
        b_lambdas: &[u64],
        cols: &mut [&mut [F]],
    ) -> (Vec<u32>, Vec<u64>) {
        let fill = self.fill_columns(a_codes, b_codes, a_lambdas, b_lambdas, cols, false);
        (fill.cell_words, fill.census.cell_skips)
    }

    /// Allocates zeroed columns of the padded height and fills them.
    pub fn generate_witness(
        &self,
        a_codes: &[u8],
        b_codes: &[u8],
        a_lambdas: &[u64],
        b_lambdas: &[u64],
        count_lookups: bool,
    ) -> TensixWitness<F> {
        let num_rows = self.num_rows();
        let mut columns: Vec<Vec<F>> = (0..NUM_MATMUL_TENSIX_COLUMNS)
            .into_par_iter()
            .map(|_| vec![F::ZERO; num_rows])
            .collect();
        let fill = {
            let mut slices: Vec<&mut [F]> = columns.iter_mut().map(|c| c.as_mut_slice()).collect();
            self.fill_columns(a_codes, b_codes, a_lambdas, b_lambdas, &mut slices, count_lookups)
        };
        TensixWitness {
            columns,
            public_inputs: self.public_inputs(),
            fill,
        }
    }

    /// The direct fill with every output. `cols` must hold `NUM_MATMUL_TENSIX_COLUMNS`
    /// columns of `num_rows()` elements; every row is written, so they need not be zeroed.
    pub(crate) fn fill_columns(
        &self,
        a_codes: &[u8],
        b_codes: &[u8],
        a_lambdas: &[u64],
        b_lambdas: &[u64],
        cols: &mut [&mut [F]],
        count_lookups: bool,
    ) -> TensixFill {
        let (h, w, k) = (self.h, self.w, self.k);
        assert_eq!(a_codes.len(), h * k, "a_codes must be h*k row-major fp8 codes");
        assert_eq!(b_codes.len(), w * k, "b_codes must be w*k column-major fp8 codes");
        assert_eq!(a_lambdas.len(), h * k, "a_lambdas must align with a_codes");
        assert_eq!(b_lambdas.len(), w * k, "b_lambdas must align with b_codes");
        assert!(k != 0 && k.is_multiple_of(GROUP_WIDTH), "k must be a positive multiple of 32");
        let rows_per_cell = self.rows_per_cell();
        let (live, num_rows, cells) = (self.live_rows(), self.num_rows(), h * w);
        assert_eq!(cols.len(), NUM_MATMUL_TENSIX_COLUMNS, "direct fill destination width");
        for col in cols.iter() {
            assert_eq!(col.len(), num_rows, "direct fill column length");
        }

        // The schedule's inverse witnesses take few distinct values: one table per kind.
        let offset_inverses = |n: usize| -> Vec<F> {
            (0..n)
                .map(|i| inverse_or_zero(F::from_canonical_usize(i) - F::from_canonical_usize(n - 1)))
                .collect()
        };
        let step_inv = offset_inverses(rows_per_cell);
        let col_inv = offset_inverses(w);
        let cells_f = F::from_canonical_usize(cells);

        let writer = DisjointColumnWriter::<F, NUM_MATMUL_TENSIX_COLUMNS>::new(cols);
        let pool: Mutex<Vec<Worker<F>>> = Mutex::new(Vec::new());
        let mut cell_outs = vec![CellOut::default(); cells];
        let mut lane_grids = vec![[0u16; LANES_PER_ROW]; live];
        let mut skip_masks = vec![0u32; live];

        cell_outs
            .par_iter_mut()
            .zip(lane_grids.par_chunks_mut(rows_per_cell))
            .zip(skip_masks.par_chunks_mut(rows_per_cell))
            .enumerate()
            .for_each(|(cell, ((cell_out, grids_out), masks_out))| {
                let (r, c) = (cell / w, cell % w);
                let popped = pool.lock().expect("worker pool").pop();
                let mut worker = popped.unwrap_or_else(|| Worker::new(rows_per_cell, count_lookups));
                let padding_onset_inv = inverse_or_zero(F::from_canonical_usize(cell) - cells_f);

                let mut acc = Fp32Triple::ZERO;
                let mut e_cell = 0u64;
                for j in 0..rows_per_cell {
                    let (base_a, base_b) = (r * k + j * GROUP_WIDTH, c * k + j * GROUP_WIDTH);
                    worker.rows[j] = [F::ZERO; NUM_MATMUL_TENSIX_COLUMNS];
                    let row: &mut MatmulTensixColumnsView<F> = worker.rows[j].borrow_mut();
                    let (out, anchors, row_binade) = fill_row_arithmetic(
                        row,
                        &a_codes[base_a..base_a + GROUP_WIDTH],
                        &b_codes[base_b..base_b + GROUP_WIDTH],
                        acc,
                    );
                    worker.anchors[j] = anchors;
                    e_cell = e_cell.max(row_binade);
                    for i in 0..GROUP_WIDTH {
                        row.lambda_a[i] = F::from_canonical_u64(a_lambdas[base_a + i]);
                        row.lambda_b[i] = F::from_canonical_u64(b_lambdas[base_b + i]);
                    }
                    let is_final = j == rows_per_cell - 1;
                    if is_final {
                        let bits = out.to_bits() as u64;
                        row.cell_result_f32_lo = F::from_canonical_u64(bits & 0xFFFF);
                        row.cell_result_f32_hi = F::from_canonical_u64(bits >> 16);
                    }
                    row.is_cell_final = F::from_bool(is_final);
                    row.cell_step = F::from_canonical_usize(j);
                    row.cell_step_inv = step_inv[j];
                    row.out_row = F::from_canonical_usize(r);
                    row.out_col = F::from_canonical_usize(c);
                    row.padding_onset_inv = padding_onset_inv;
                    row.operand_index_base_a = F::from_canonical_usize(r * k);
                    row.operand_index_base_b = F::from_canonical_usize(h * k + c * k);
                    row.col_carry = F::from_bool(c == w - 1);
                    row.col_carry_inv = col_inv[c];
                    acc = out;
                }

                // Census post-pass: E_CELL needs the whole cell; an empty lane uses E_CELL.
                let mut cell_skips = 0u64;
                for j in 0..rows_per_cell {
                    let (base_a, base_b) = (r * k + j * GROUP_WIDTH, c * k + j * GROUP_WIDTH);
                    let anchors = worker.anchors[j];
                    let row: &mut MatmulTensixColumnsView<F> = worker.rows[j].borrow_mut();
                    row.e_cell = F::from_canonical_u64(e_cell);
                    row.cell_nonzero = F::from_bool(e_cell != 0);
                    let grids: [u64; LANES_PER_ROW] = core::array::from_fn(|l| match (e_cell, anchors[l]) {
                        (0, _) => 0,
                        (_, 0) => e_cell,
                        (_, anchor) => (anchor + LANE_ANCHOR_GRID_OFFSET).max(e_cell),
                    });
                    let mut mask = 0u32;
                    for l in 0..LANES_PER_ROW {
                        row.lanes[l].grid = F::from_canonical_u64(grids[l]);
                    }
                    for i in 0..GROUP_WIDTH {
                        let skipped = skip(a_lambdas[base_a + i], b_lambdas[base_b + i], grids[lane_of(i)]);
                        row.skip_flag[i] = F::from_bool(skipped);
                        mask |= (skipped as u32) << i;
                    }
                    cell_skips += mask.count_ones() as u64;
                    row.cell_skips = F::from_canonical_u64(cell_skips);
                    grids_out[j] = grids.map(|g| g as u16);
                    masks_out[j] = mask;
                    if let Some(counts) = worker.counts.as_mut() {
                        counts.count_row(row, 1);
                    }
                    // SAFETY: each live cell owns its row range; padding rows are written after.
                    unsafe { writer.write_row(cell * rows_per_cell + j, &worker.rows[j]) };
                }
                *cell_out = CellOut {
                    word: acc.to_bits(),
                    skips: cell_skips,
                    e_cell: e_cell as u16,
                };
                pool.lock().expect("worker pool").push(worker);
            });

        // Phantom cells: single-row, zero products, +0 accumulator; only the walk differs.
        let mut phantom = MatmulTensixColumnsView::<F>::default();
        fill_row_arithmetic(&mut phantom, &[0; GROUP_WIDTH], &[0; GROUP_WIDTH], Fp32Triple::ZERO);
        phantom.is_cell_final = F::ONE;
        phantom.is_padding = F::ONE;
        phantom.cell_step_inv = step_inv[0];
        (live..num_rows).into_par_iter().for_each(|t_row| {
            let cell = cells + (t_row - live);
            let (r, c) = (cell / w, cell % w);
            let mut row = phantom;
            row.out_row = F::from_canonical_usize(r);
            row.out_col = F::from_canonical_usize(c);
            row.padding_onset_inv = inverse_or_zero(F::from_canonical_usize(cell) - cells_f);
            row.operand_index_base_a = F::from_canonical_usize(r * k);
            row.operand_index_base_b = F::from_canonical_usize(h * k + c * k);
            row.col_carry = F::from_bool(c == w - 1);
            row.col_carry_inv = col_inv[c];
            let values: &Row<F> = row.borrow();
            // SAFETY: the live jobs have finished and each padding row is written once.
            unsafe { writer.write_row(t_row, values) };
        });

        let lookups = count_lookups.then(|| {
            let mut total = TensixLookupCounts::default();
            for worker in pool.into_inner().expect("worker pool") {
                total.merge(worker.counts.as_ref().expect("counting workers"));
            }
            total.count_row(&phantom, (num_rows - live) as u64);
            total
        });
        TensixFill {
            cell_words: cell_outs.iter().map(|c| c.word).collect(),
            census: TensixCensus {
                e_cell: cell_outs.iter().map(|c| c.e_cell).collect(),
                lane_grids,
                skip_masks,
                cell_skips: cell_outs.iter().map(|c| c.skips).collect(),
            },
            lookups,
        }
    }
}
