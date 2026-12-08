//! Production trace fill for the Tensix matmul AIR.
//!
//! [`MatmulStarkTensix::generate_columns`] has the shape of the H100 direct fill: the trace is
//! written column-major into caller-owned zeroed buffers, one parallel job per cell, and the
//! cell results come out of the same replay. [`MatmulStarkTensix::fill_columns`] additionally
//! returns the census outputs. Rows are built in per-worker scratch that is reused across cells.
//!
//! The row arithmetic is `super::stark`'s; `generate_trace` stays the row-major reference and
//! the two are compared cell for cell in `super::prove_tests`.

use core::borrow::{Borrow, BorrowMut};
use std::sync::Mutex;

use plonky2::field::extension::Extendable;
use plonky2::hash::hash_types::RichField;
use plonky2_maybe_rayon::{IndexedParallelIterator, MaybeIntoParIter, MaybeParChunksMut, MaybeParIterMut, ParallelIterator};

#[cfg(test)]
use super::columns::NUM_MATMUL_PUBLIC_INPUTS;
use super::columns::{GROUP_WIDTH, LANES_PER_ROW, MatmulTensixColumnsView, NUM_MATMUL_TENSIX_COLUMNS, lane_of};
use super::stark::{Fp32Triple, LANE_ANCHOR_GRID_OFFSET, MatmulStarkTensix, fill_row_arithmetic};
use crate::v4::circuit::unpredictability::skip;
use crate::v4::circuit::utils::witness::DisjointColumnWriter;

type Row<F> = [F; NUM_MATMUL_TENSIX_COLUMNS];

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
}

/// A complete standalone witness: columns padded to the supported height, and the fill outputs.
#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct TensixWitness<F> {
    pub columns: Vec<Vec<F>>,
    pub public_inputs: [F; NUM_MATMUL_PUBLIC_INPUTS],
    pub fill: TensixFill,
}

/// Per-worker scratch, reused across the cells a worker fills.
struct Worker<F> {
    rows: Vec<Row<F>>,
    anchors: Vec<[u64; LANES_PER_ROW]>,
}

impl<F: RichField> Worker<F> {
    fn new(rows_per_cell: usize) -> Self {
        Self {
            rows: vec![[F::ZERO; NUM_MATMUL_TENSIX_COLUMNS]; rows_per_cell],
            anchors: vec![[0; LANES_PER_ROW]; rows_per_cell],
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
    pub(crate) fn generate_columns(
        &self,
        a_codes: &[u8],
        b_codes: &[u8],
        a_lambdas: &[u64],
        b_lambdas: &[u64],
        cols: &mut [&mut [F]],
    ) -> (Vec<u32>, Vec<u64>) {
        let fill = self.fill_columns(a_codes, b_codes, a_lambdas, b_lambdas, cols);
        (fill.cell_words, fill.census.cell_skips)
    }

    /// Allocates zeroed columns of the padded height and fills them.
    #[cfg(test)]
    pub(crate) fn generate_witness(
        &self,
        a_codes: &[u8],
        b_codes: &[u8],
        a_lambdas: &[u64],
        b_lambdas: &[u64],
    ) -> TensixWitness<F> {
        let num_rows = self.num_rows();
        let mut columns: Vec<Vec<F>> = (0..NUM_MATMUL_TENSIX_COLUMNS)
            .into_par_iter()
            .map(|_| vec![F::ZERO; num_rows])
            .collect();
        let fill = {
            let mut slices: Vec<&mut [F]> = columns.iter_mut().map(|c| c.as_mut_slice()).collect();
            self.fill_columns(a_codes, b_codes, a_lambdas, b_lambdas, &mut slices)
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
                let mut worker = popped.unwrap_or_else(|| Worker::new(rows_per_cell));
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

        TensixFill {
            cell_words: cell_outs.iter().map(|c| c.word).collect(),
            census: TensixCensus {
                e_cell: cell_outs.iter().map(|c| c.e_cell).collect(),
                lane_grids,
                skip_masks,
                cell_skips: cell_outs.iter().map(|c| c.skips).collect(),
            },
        }
    }
}
