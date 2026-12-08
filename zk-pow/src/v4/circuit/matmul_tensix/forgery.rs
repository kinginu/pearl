//! Test-only forgeries of an honest Tensix matmul trace that keep every arithmetic
//! constraint, so that only the lookup argument can reject them.

use plonky2::hash::hash_types::RichField;

use super::columns::{MATMUL_TENSIX_COL_MAP, MatmulTensixColumnsView, NUM_MATMUL_TENSIX_COLUMNS};

fn view_at<F: RichField>(cols: &[&mut [F]], row: usize) -> MatmulTensixColumnsView<F> {
    let values: [F; NUM_MATMUL_TENSIX_COLUMNS] = core::array::from_fn(|c| cols[c][row]);
    values.into()
}

/// Flips the final step's round-up bit on cell-final `row` and repairs its dependants,
/// ending in another cell word. `None` if the row cannot host the forgery.
pub(crate) fn forge_round_up<F: RichField>(cols: &mut [&mut [F]], row: usize) -> Option<u32> {
    let v = |x: F| x.to_canonical_u64();
    let view = view_at(cols, row);
    let st = &view.steps[1];
    if view.is_cell_final != F::ONE || view.is_padding != F::ZERO || st.sum_is_zero != F::ZERO || st.round_carry != F::ZERO {
        return None;
    }
    let q = v(st.normalized_lo) | (v(st.normalized_hi) << 16);
    let round_up = 1 - v(st.round_up);
    let significand = q + round_up;
    if significand >= 1 << 24 {
        return None;
    }
    let gap = F::TWO * st.normalized_remainder - st.truncation_power;
    let slack = if round_up == 1 { gap } else { -gap - F::ONE };
    let word = (v(st.out_sign) << 31) | (v(st.out_exponent) << 23) | (significand - (1 << 23));
    let m = &MATMUL_TENSIX_COL_MAP;
    let step = &m.steps[1];
    for (col, value) in [
        (step.round_up, F::from_canonical_u64(round_up)),
        (step.round_slack, slack),
        (
            step.carry_slack_inverse,
            F::from_canonical_u64((1 << 24) - significand).inverse(),
        ),
        (step.out_significand, F::from_canonical_u64(significand)),
        (m.cell_result_f32_lo, F::from_canonical_u64(word & 0xFFFF)),
        (m.cell_result_f32_hi, F::from_canonical_u64(word >> 16)),
    ] {
        cols[col][row] = value;
    }
    Some(word as u32)
}

/// Declares that the cell occupying `rows` skips no summand.
pub(crate) fn forge_no_skips<F: RichField>(cols: &mut [&mut [F]], rows: core::ops::Range<usize>) {
    let m = &MATMUL_TENSIX_COL_MAP;
    for col in m.skip_flag.into_iter().chain([m.cell_skips]) {
        cols[col][rows.clone()].fill(F::ZERO);
    }
}

/// Swaps products `x` and `y` of `row` (codes and lambdas) and re-witnesses the cell in
/// `rows`, leaving only the operand channel to reject. Returns the cell word and skip count.
pub(crate) fn forge_product_swap<F: RichField>(
    cols: &mut [&mut [F]],
    rows: core::ops::Range<usize>,
    row: usize,
    x: usize,
    y: usize,
) -> (u32, u64) {
    use super::columns::{GROUP_WIDTH, LANES_PER_ROW, lane_of};
    use super::stark::{Fp32Triple, LANE_ANCHOR_GRID_OFFSET, fill_row_arithmetic};
    use crate::v4::circuit::unpredictability::skip;

    let v = |f: F| f.to_canonical_u64();
    let mut acc = Fp32Triple::ZERO;
    let mut e_cell = 0u64;
    let mut views = Vec::new();
    let mut anchors = Vec::new();
    for r in rows.clone() {
        let old = view_at(cols, r);
        let mut ca: Vec<u8> = old.operand_codes_a.iter().map(|&c| v(c) as u8).collect();
        let mut cb: Vec<u8> = old.operand_codes_b.iter().map(|&c| v(c) as u8).collect();
        let (mut la, mut lb) = (old.lambda_a, old.lambda_b);
        if r == row {
            ca.swap(x, y);
            cb.swap(x, y);
            la.swap(x, y);
            lb.swap(x, y);
        }
        let mut new = MatmulTensixColumnsView::<F>::default();
        let (out, lanes, bin) = fill_row_arithmetic(&mut new, &ca, &cb, acc);
        new.is_cell_final = old.is_cell_final;
        new.is_padding = old.is_padding;
        new.cell_step = old.cell_step;
        new.cell_step_inv = old.cell_step_inv;
        new.out_row = old.out_row;
        new.out_col = old.out_col;
        new.padding_onset_inv = old.padding_onset_inv;
        new.operand_index_base_a = old.operand_index_base_a;
        new.operand_index_base_b = old.operand_index_base_b;
        new.col_carry = old.col_carry;
        new.col_carry_inv = old.col_carry_inv;
        new.lambda_a = la;
        new.lambda_b = lb;
        acc = out;
        e_cell = e_cell.max(bin);
        anchors.push(lanes);
        views.push(new);
    }
    let word = acc.to_bits();
    let last = views.len() - 1;
    views[last].cell_result_f32_lo = F::from_canonical_u64(u64::from(word) & 0xFFFF);
    views[last].cell_result_f32_hi = F::from_canonical_u64(u64::from(word) >> 16);
    let mut skips = 0u64;
    for (view, anchor) in views.iter_mut().zip(&anchors) {
        view.e_cell = F::from_canonical_u64(e_cell);
        view.cell_nonzero = F::from_bool(e_cell != 0);
        let grids: [u64; LANES_PER_ROW] = core::array::from_fn(|l| match (e_cell, anchor[l]) {
            (0, _) => 0,
            (_, 0) => e_cell,
            (_, a) => (a + LANE_ANCHOR_GRID_OFFSET).max(e_cell),
        });
        for l in 0..LANES_PER_ROW {
            view.lanes[l].grid = F::from_canonical_u64(grids[l]);
        }
        for i in 0..GROUP_WIDTH {
            let skipped = skip(v(view.lambda_a[i]), v(view.lambda_b[i]), grids[lane_of(i)]);
            view.skip_flag[i] = F::from_bool(skipped);
            skips += u64::from(skipped);
        }
        view.cell_skips = F::from_canonical_u64(skips);
    }
    for (r, view) in rows.zip(views) {
        let values: [F; NUM_MATMUL_TENSIX_COLUMNS] = view.into();
        for (c, value) in values.into_iter().enumerate() {
            cols[c][r] = value;
        }
    }
    (word, skips)
}
