//! Direct-fill, differential and standalone-proof tests for the Tensix matmul table.
//!
//! The table is proven alone with the batch prover and the consensus STARK config. Its
//! cross-table channels (operands, cell results, every LUT) are detached for that, so a
//! standalone proof covers the arithmetic constraints only; lookup-borne facts are checked
//! here against the native table mirrors of `super::tests`.
//!
//! The `#[ignore]` tests are measurements, driven by `TENSIX_PROVE_SHAPE=h,w,k`,
//! `TENSIX_PROVE_DEVICE=tensix|b200|h100` and `TENSIX_PROVE_TRACE_ONLY` (skip the proof).

use core::borrow::Borrow;
use std::time::Instant;

use anyhow::Result;
use plonky2::field::extension::{Extendable, FieldExtension};
use plonky2::field::goldilocks_field::GoldilocksField;
use plonky2::field::packed::PackedField;
use plonky2::field::polynomial::PolynomialValues;
use plonky2::field::types::{Field, PrimeField64};
use plonky2::hash::hash_types::RichField;
use plonky2::plonk::circuit_builder::CircuitBuilder;
use plonky2::plonk::config::PoseidonGoldilocksConfig;
use plonky2::util::timing::TimingTree;
use plonky2_maybe_rayon::{MaybeIntoParIter, ParallelIterator};
use starky::batch_proof::BatchStarkProofWithPublicInputs;
use starky::batch_prover::batch_prove;
use starky::batch_stark::BatchStark;
use starky::batch_verifier::batch_verify;
use starky::constraint_consumer::{ConstraintConsumer, RecursiveConstraintConsumer};
use starky::evaluation_frame::{StarkEvaluationFrame, StarkFrame};
use starky::stark::Stark;

use super::columns::*;
use super::ctl::matmul_tensix_lut_lookups;
use super::forgery::{forge_no_skips, forge_round_up};
use super::stark::{LANE_ANCHOR_GRID_OFFSET, LANE_EXPONENT_OFFSET, MAX_OUT_EXPONENT, MatmulStarkTensix, OUTPUT_BINADE_OFFSET};
use super::tests::reference::{self, SplitMix64};
use super::tests::{check_lookup, codes, policy_census, test_lambdas, to_u64};
use super::witness::{TensixFill, TensixWitness};
use crate::v4::circuit::config::v4_stark_config;
use crate::v4::circuit::luts::LutTable;
use crate::v4::circuit::luts::tensix::TENSIX_ALIGN_SLOTS;
use crate::v4::circuit::matmul_b200_stark::MatmulStarkB200;
use crate::v4::circuit::matmul_h100::MatmulStarkH100;
use crate::v4::circuit::unpredictability::SKIP_THRESHOLD_OFFSET;

const D: usize = 2;
type F = GoldilocksField;
type C = PoseidonGoldilocksConfig;
type S = MatmulStarkTensix<F, D>;
type Trace = Vec<PolynomialValues<F>>;
type Proof = BatchStarkProofWithPublicInputs<F, C, D>;

const LAMBDA_SEED_A: u64 = 0xA24BAED4963EE407;
const LAMBDA_SEED_B: u64 = 0x9FB21C651E98DF25;

// ==================================================================================================
// Standalone proving
// ==================================================================================================

/// A table's AIR with its cross-table channels detached, so the batch prover takes it alone.
struct Standalone<T>(T);

impl<F2: RichField + Extendable<D2>, T: Stark<F2, D2>, const D2: usize> Stark<F2, D2> for Standalone<T> {
    type EvaluationFrame<FE, P, const D3: usize>
        = T::EvaluationFrame<FE, P, D3>
    where
        FE: FieldExtension<D3, BaseField = F2>,
        P: PackedField<Scalar = FE>;

    type EvaluationFrameTarget = T::EvaluationFrameTarget;

    fn eval_packed_generic<FE, P, const D3: usize>(
        &self,
        vars: &Self::EvaluationFrame<FE, P, D3>,
        yield_constr: &mut ConstraintConsumer<P>,
    ) where
        FE: FieldExtension<D3, BaseField = F2>,
        P: PackedField<Scalar = FE>,
    {
        self.0.eval_packed_generic(vars, yield_constr)
    }

    fn eval_ext_circuit(
        &self,
        builder: &mut CircuitBuilder<F2, D2>,
        vars: &Self::EvaluationFrameTarget,
        yield_constr: &mut RecursiveConstraintConsumer<F2, D2>,
    ) {
        self.0.eval_ext_circuit(builder, vars, yield_constr)
    }

    fn constraint_degree(&self) -> usize {
        self.0.constraint_degree()
    }
}

fn prove_alone<T: Stark<F, D>>(stark: &Standalone<T>, trace: Trace, public_inputs: &[F]) -> Result<Proof> {
    let mut timing = TimingTree::new("standalone matmul", log::Level::Debug);
    batch_prove::<F, C, D, 1>(
        &[stark as &dyn BatchStark<F, D>],
        &v4_stark_config(),
        [trace],
        &[public_inputs.to_vec()],
        &[],
        &[],
        true,
        None,
        None,
        &mut timing,
    )
}

fn verify_alone<T: Stark<F, D>>(stark: &Standalone<T>, proof: &Proof, public_inputs: &[F]) -> Result<()> {
    anyhow::ensure!(
        proof.public_inputs == [public_inputs.to_vec()],
        "the proof's public inputs differ from the statement's"
    );
    batch_verify::<F, C, D, 1>(
        &[stark as &dyn BatchStark<F, D>],
        &v4_stark_config(),
        proof,
        &[],
        &[],
        true,
        None,
        None,
        &Default::default(),
    )
}

enum Outcome {
    Verified,
    ProverRejected(String),
    VerifierRejected(String),
}

impl Outcome {
    fn describe(&self) -> String {
        match self {
            Self::Verified => "verified".to_owned(),
            Self::ProverRejected(e) => format!("proving failed: {e}"),
            Self::VerifierRejected(e) => format!("verification rejected: {e}"),
        }
    }
}

fn prove_and_verify(program: &S, trace: Trace) -> Outcome {
    let stark = Standalone(program.clone());
    let pis = program.public_inputs();
    match prove_alone(&stark, trace, &pis) {
        Err(e) => Outcome::ProverRejected(format!("{e:#}")),
        Ok(proof) => match verify_alone(&stark, &proof, &pis) {
            Ok(()) => Outcome::Verified,
            Err(e) => Outcome::VerifierRejected(format!("{e:#}")),
        },
    }
}

// ==================================================================================================
// Trace helpers
// ==================================================================================================

fn witness_for(program: &S, a: &[u8], b: &[u8]) -> TensixWitness<F> {
    program.generate_witness(
        a,
        b,
        &test_lambdas(program.h * program.k, LAMBDA_SEED_A),
        &test_lambdas(program.w * program.k, LAMBDA_SEED_B),
    )
}

// ==================================================================================================
// Lookup multiplicities, written out by hand: cross-checks the declared inventory
// ==================================================================================================

/// Multiplicity of every key the trace looks up, per committed table. Padding rows included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TensixLookupCounts {
    /// TENSIXALIGN, indexed by the key `code_a + 2^8 code_b + 2^16 shift`.
    pub(super) tensix_align: Vec<u64>,
    /// TENSIXSHIFT, indexed by the key.
    pub(super) tensix_shift: Vec<u64>,
    /// WIDTH32, indexed by the key (entry 0 is unused).
    pub(super) width32: Vec<u64>,
    /// BYTES2, indexed by `key_0 + 2^8 key_1`.
    pub(super) bytes2: Vec<u64>,
    /// RANGE16, indexed by the key.
    pub(super) range16: Vec<u64>,
    /// Lookups whose key is outside its table; 0 for every trace this module generates.
    pub(super) out_of_domain: u64,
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
    fn total(&self) -> u64 {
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

    fn range16(&mut self, key: u64, weight: u64) {
        bump(&mut self.range16, &mut self.out_of_domain, key, weight);
    }

    fn term(&mut self, t: &TermView<F>, weight: u64) {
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
    fn count_row(&mut self, row: &MatmulTensixColumnsView<F>, weight: u64) {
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

/// The multiplicities of a column-major trace, row by row with [`TensixLookupCounts::count_row`].
pub(super) fn trace_counts(columns: &[Vec<F>]) -> TensixLookupCounts {
    let mut counts = TensixLookupCounts::default();
    let mut row = [F::ZERO; NUM_MATMUL_TENSIX_COLUMNS];
    for r in 0..columns[0].len() {
        for (value, column) in row.iter_mut().zip(columns) {
            *value = column[r];
        }
        counts.count_row(row.borrow(), 1);
    }
    counts
}

fn polys(columns: Vec<Vec<F>>) -> Trace {
    columns.into_iter().map(PolynomialValues::new).collect()
}

fn column_slices(trace: &mut [PolynomialValues<F>]) -> Vec<&mut [F]> {
    trace.iter_mut().map(|column| column.values.as_mut_slice()).collect()
}

fn row_at(trace: &[PolynomialValues<F>], r: usize) -> [F; NUM_MATMUL_TENSIX_COLUMNS] {
    core::array::from_fn(|c| trace[c].values[r])
}

fn view_at(trace: &[PolynomialValues<F>], r: usize) -> MatmulTensixColumnsView<F> {
    row_at(trace, r).into()
}

/// Rows of `trace` on which some arithmetic constraint does not vanish (wrap included).
fn constraint_violations(program: &S, trace: &[PolynomialValues<F>]) -> Vec<usize> {
    let n = trace[0].len();
    let pis = program.public_inputs();
    (0..n)
        .into_par_iter()
        .filter(|&i| {
            let (lv, nv) = (row_at(trace, i), row_at(trace, (i + 1) % n));
            let frame = StarkFrame::from_values(&lv, &nv, &pis);
            let mut consumer = ConstraintConsumer::new(
                vec![F::from_canonical_u64(2), F::from_canonical_u64(0x876543210)],
                F::from_bool(i != n - 1),
                F::from_bool(i == 0),
                F::from_bool(i == n - 1),
            );
            program.eval_packed_generic(&frame, &mut consumer);
            consumer.accumulators().into_iter().any(|acc| acc != F::ZERO)
        })
        .collect()
}

/// Lookup instances of `trace` that the native table mirrors do not serve (a few per lookup).
fn lookup_failures(program: &S, trace: &[PolynomialValues<F>]) -> Vec<String> {
    let pis = program.public_inputs();
    let lookups = matmul_tensix_lut_lookups::<F>();
    (0..lookups.len())
        .into_par_iter()
        .flat_map_iter(|n| {
            let l = &lookups[n];
            let mut failures = Vec::new();
            for row in 0..trace[0].len() {
                let filter = l.filter.eval_table(trace, row, &pis);
                if filter == F::ZERO {
                    continue;
                }
                let keys: Vec<u64> = l.keys.iter().map(|c| to_u64(c.eval_table(trace, row, &pis))).collect();
                let values: Vec<F> = l.values.iter().map(|c| c.eval_table(trace, row, &pis)).collect();
                if filter != F::ONE {
                    failures.push(format!("lookup {n} row {row}: filter {filter}"));
                } else if let Err(e) = check_lookup(l.table, &keys, &values) {
                    failures.push(format!("lookup {n} row {row}: {e}"));
                }
                if failures.len() >= 4 {
                    break;
                }
            }
            failures
        })
        .collect()
}

/// The multiplicities of `trace` from the declared inventory, independent of the fill's count.
fn inventory_counts(program: &S, trace: &[PolynomialValues<F>]) -> TensixLookupCounts {
    let pis = program.public_inputs();
    let mut counts = TensixLookupCounts::default();
    for l in matmul_tensix_lut_lookups::<F>() {
        for row in 0..trace[0].len() {
            let filter = l.filter.eval_table(trace, row, &pis);
            if filter == F::ZERO {
                continue;
            }
            assert_eq!(filter, F::ONE, "filters are boolean on honest traces");
            let keys: Vec<u64> = l.keys.iter().map(|c| to_u64(c.eval_table(trace, row, &pis))).collect();
            let (table, key) = match l.table {
                LutTable::TensixAlign => (&mut counts.tensix_align, keys[0]),
                LutTable::TensixShift => (&mut counts.tensix_shift, keys[0]),
                LutTable::Width32 => (&mut counts.width32, keys[0]),
                LutTable::Bytes2 => {
                    assert!(keys[0] < 256 && keys[1] < 256, "BYTES2 keys {keys:?} at row {row}");
                    (&mut counts.bytes2, keys[0] | (keys[1] << 8))
                }
                LutTable::Range16 => (&mut counts.range16, keys[0]),
                other => panic!("unexpected table {other:?}"),
            };
            table[key as usize] += 1;
        }
    }
    counts
}

/// Every output of the fill against the trace columns, the replay and the policy definition.
fn check_fill_outputs(program: &S, a: &[u8], b: &[u8], fill: &TensixFill, trace: &[PolynomialValues<F>]) {
    let (h, w, k, rpc) = (program.h, program.w, program.k, program.rows_per_cell());
    let la = test_lambdas(h * k, LAMBDA_SEED_A);
    let lb = test_lambdas(w * k, LAMBDA_SEED_B);
    let census = &fill.census;
    assert_eq!(fill.cell_words.len(), h * w);
    assert_eq!(census.lane_grids.len(), program.live_rows());
    assert_eq!(census.skip_masks.len(), program.live_rows());
    let m = &MATMUL_TENSIX_COL_MAP;
    (0..h * w).into_par_iter().for_each(|cell| {
        let (r, c) = (cell / w, cell % w);
        let (ar, bc) = (&a[r * k..(r + 1) * k], &b[c * k..(c + 1) * k]);
        let label = format!("{h}x{w}x{k} cell {cell}");

        // Cell result: the reference replay, and the committed limbs of the cell-final row.
        let want = *reference::cell_partials(ar, bc).last().unwrap();
        assert_eq!(fill.cell_words[cell], want, "{label}: word");
        let last = (cell + 1) * rpc - 1;
        let value = |col: usize, row: usize| to_u64(trace[col].values[row]);
        assert_eq!(value(m.is_cell_final, last), 1, "{label}: final flag");
        assert_eq!(
            value(m.cell_result_f32_lo, last) | (value(m.cell_result_f32_hi, last) << 16),
            want as u64,
            "{label}: committed word"
        );

        // Census: the policy definition, and the committed columns.
        let (e_cell, grids, skips) = policy_census(ar, bc, &la[r * k..(r + 1) * k], &lb[c * k..(c + 1) * k]);
        assert_eq!(census.e_cell[cell] as u64, e_cell, "{label}: E_CELL");
        assert_eq!(census.cell_skips[cell], skips, "{label}: skips");
        assert_eq!(value(m.cell_skips, last), skips, "{label}: committed skips");
        let mut mask_total = 0u64;
        for j in 0..rpc {
            let row = cell * rpc + j;
            assert_eq!(value(m.e_cell, row), e_cell, "{label}: committed E_CELL");
            for l in 0..LANES_PER_ROW {
                let want_grid = grids[j * GROUP_WIDTH + l * LANE_WIDTH];
                assert_eq!(census.lane_grids[row][l] as u64, want_grid, "{label}: grid row {j} lane {l}");
                assert_eq!(value(m.lanes[l].grid, row), want_grid, "{label}: committed grid");
            }
            for i in 0..GROUP_WIDTH {
                let flag = (census.skip_masks[row] >> i) & 1;
                assert_eq!(value(m.skip_flag[i], row), flag as u64, "{label}: committed skip flag");
            }
            mask_total += census.skip_masks[row].count_ones() as u64;
        }
        assert_eq!(mask_total, skips, "{label}: skip masks");
    });
}

// ==================================================================================================
// Direct fill against the row-major reference
// ==================================================================================================

#[test]
fn direct_fill_matches_row_major_trace() {
    for (h, w, k, seed, generator) in [
        (3usize, 5usize, 128usize, 1u64, reference::byte_realistic as fn(u64) -> u8),
        (2, 2, 1024, 2, reference::byte_uniform),
        (4, 4, 64, 3, reference::byte_sparse),
        (1, 1, 4096, 4, reference::byte_realistic),
        (4, 8, 32, 5, reference::byte_uniform),
        (2, 2, 32, 6, reference::byte_sparse),
    ] {
        let program = S::new(h, w, k);
        let a = codes(h * k, seed, generator);
        let b = codes(w * k, seed ^ 0xABCD, generator);
        let la = test_lambdas(h * k, LAMBDA_SEED_A);
        let lb = test_lambdas(w * k, LAMBDA_SEED_B);
        let (rows, pis) = program.generate_trace(&a, &b, &la, &lb);
        let witness = program.generate_witness(&a, &b, &la, &lb);
        assert_eq!(witness.public_inputs, pis);
        assert_eq!(witness.columns.len(), NUM_MATMUL_TENSIX_COLUMNS);
        for (c, column) in witness.columns.iter().enumerate() {
            assert_eq!(column.len(), rows.len());
            for (r, row) in rows.iter().enumerate() {
                assert_eq!(column[r], row[c], "{h}x{w}x{k}: column {c} row {r}");
            }
        }

        // The driver-shaped entry point writes the same trace over stale buffers.
        let mut stale: Vec<Vec<F>> = vec![vec![F::NEG_ONE; rows.len()]; NUM_MATMUL_TENSIX_COLUMNS];
        let (words, skips) = {
            let mut slices: Vec<&mut [F]> = stale.iter_mut().map(|c| c.as_mut_slice()).collect();
            program.generate_columns(&a, &b, &la, &lb, &mut slices)
        };
        assert_eq!(stale, witness.columns);
        assert_eq!(words, witness.fill.cell_words);
        assert_eq!(skips, witness.fill.census.cell_skips);

        let trace = polys(witness.columns.clone());
        check_fill_outputs(&program, &a, &b, &witness.fill, &trace);
        let counted = trace_counts(&witness.columns);
        assert_eq!(counted.out_of_domain, 0);
        assert_eq!(counted, inventory_counts(&program, &trace), "{h}x{w}x{k}: multiplicities");
        assert!(counted.total() <= (matmul_tensix_lut_lookups::<F>().len() * rows.len()) as u64);
    }
}

// ==================================================================================================
// Differential test on random tiles
// ==================================================================================================

const FAMILIES: usize = 7;

fn family_byte(family: usize, x: u64) -> u8 {
    let sign = (((x >> 40) & 1) as u8) << 7;
    match family {
        0 => reference::byte_realistic(x),
        1 => reference::byte_uniform(x),
        2 => reference::byte_sparse(x),
        // Subnormals, with a few small normals and zeros.
        3 => match x % 8 {
            0 => sign,
            1 => sign | 0x08 | ((x >> 8) & 7) as u8,
            _ => sign | (1 + (x >> 8) % 7) as u8,
        },
        // The saturated codes, with a few arbitrary ones.
        4 => match x % 16 {
            0 => reference::byte_uniform(x >> 8),
            _ => sign | 0x7E,
        },
        5 => reference::byte_realistic(x),
        // Signed zeros only.
        _ => sign,
    }
}

fn random_tile(t: usize) -> (S, Vec<u8>, Vec<u8>, usize) {
    let mut rng = SplitMix64(0x7E57_0000 + t as u64);
    let (h, w, k) = match t {
        0..40 => (
            1 + (rng.next() % 6) as usize,
            1 + (rng.next() % 6) as usize,
            32 * (1 + (rng.next() % 12) as usize),
        ),
        40..48 => (1 + (rng.next() % 3) as usize, 1 + (rng.next() % 3) as usize, 1024),
        _ => (1 + (rng.next() % 2) as usize, 1 + (rng.next() % 2) as usize, 4096),
    };
    let family = t % FAMILIES;
    let mut a: Vec<u8> = (0..h * k).map(|_| family_byte(family, rng.next())).collect();
    let mut b: Vec<u8> = (0..w * k).map(|_| family_byte(family, rng.next())).collect();
    if family == 5 {
        // One zero row on each side: a zero row and a zero column of cells.
        a[..k].fill(0x00);
        b[(w - 1) * k..]
            .iter_mut()
            .enumerate()
            .for_each(|(i, x)| *x = ((i & 1) as u8) << 7);
    }
    (S::new(h, w, k), a, b, family)
}

#[test]
fn random_tiles_match_replay_and_census() {
    const TILES: usize = 56;
    let mut seen = [0usize; FAMILIES];
    let (mut small_k, mut large_k, mut cells) = (0, 0, 0);
    for t in 0..TILES {
        let (program, a, b, family) = random_tile(t);
        let (h, w, k) = (program.h, program.w, program.k);
        let witness = witness_for(&program, &a, &b);
        let trace = polys(witness.columns.clone());
        check_fill_outputs(&program, &a, &b, &witness.fill, &trace);
        let label = format!("tile {t} ({h}x{w}x{k}, family {family})");
        let bad = constraint_violations(&program, &trace);
        assert!(bad.is_empty(), "{label}: constraint rows {:?}", &bad[..bad.len().min(8)]);
        let failures = lookup_failures(&program, &trace);
        assert!(failures.is_empty(), "{label}: {:?}", &failures[..failures.len().min(8)]);
        assert_eq!(trace_counts(&witness.columns).out_of_domain, 0, "{label}");

        let words = &witness.fill.cell_words;
        match family {
            3 => assert!(a.iter().any(|&x| x & 0x78 == 0 && x & 7 != 0), "{label}: no subnormal"),
            // 448 * 448 has binade 17, the top of the product range.
            4 => assert!(
                witness.fill.census.e_cell.iter().any(|&e| e >= 17 + 139),
                "{label}: no saturated product"
            ),
            5 => {
                assert!(words[..w].iter().all(|&x| x == 0), "{label}: zero A row");
                assert!(words.iter().skip(w - 1).step_by(w).all(|&x| x == 0), "{label}: zero B row");
            }
            6 => {
                assert!(words.iter().all(|&x| x == 0), "{label}: zero tile");
                assert!(witness.fill.census.e_cell.iter().all(|&e| e == 0), "{label}: zero census");
            }
            _ => {}
        }
        seen[family] += 1;
        cells += h * w;
        if k >= 1024 {
            large_k += 1;
        } else {
            small_k += 1;
        }
    }
    println!("random tiles: {TILES} ({small_k} small k, {large_k} with k in {{1024, 4096}}), {cells} cells");
    assert!(seen.iter().all(|&n| n >= 6) && small_k >= 30 && large_k >= 14);
}

// ==================================================================================================
// Standalone proofs
// ==================================================================================================

fn small_tile() -> (S, Vec<u8>, Vec<u8>) {
    let program = S::new(4, 4, 128);
    let a = codes(4 * 128, 11, reference::byte_realistic);
    let b = codes(4 * 128, 12, reference::byte_realistic);
    (program, a, b)
}

#[test]
fn standalone_proof_verifies() {
    let (program, a, b) = small_tile();
    let witness = witness_for(&program, &a, &b);
    let trace = polys(witness.columns);
    assert!(constraint_violations(&program, &trace).is_empty());
    let stark = Standalone(program.clone());
    let pis = program.public_inputs();
    let proof = prove_alone(&stark, trace, &pis).expect("honest trace proves");
    verify_alone(&stark, &proof, &pis).expect("honest proof verifies");

    // The proof is bound to the geometry: another tile shape's statement rejects it.
    let other = S::new(4, 4, 96);
    assert!(verify_alone(&Standalone(other.clone()), &proof, &other.public_inputs()).is_err());
    let mut forged = proof.clone();
    forged.public_inputs[0] = other.public_inputs().to_vec();
    assert!(verify_alone(&Standalone(other.clone()), &forged, &other.public_inputs()).is_err());
}

/// A live, non-final row whose two steps are nonzero, and a live cell-final row likewise.
fn tamper_rows(program: &S, trace: &[PolynomialValues<F>]) -> (usize, usize) {
    let nonzero = |r: usize| {
        let v = view_at(trace, r);
        v.steps.iter().all(|s| s.sum_is_zero == F::ZERO)
    };
    let rpc = program.rows_per_cell();
    let inner = (0..program.live_rows()).find(|&r| r % rpc != rpc - 1 && nonzero(r)).unwrap();
    let last = (0..program.live_rows()).find(|&r| r % rpc == rpc - 1 && nonzero(r)).unwrap();
    (inner, last)
}

/// `(what, row, column, change)`.
type Tamper = (&'static str, usize, usize, fn(F) -> F);

#[test]
fn tampered_traces_are_rejected() {
    let (program, a, b) = small_tile();
    let honest = polys(witness_for(&program, &a, &b).columns);
    let (inner, last) = tamper_rows(&program, &honest);
    let m = &MATMUL_TENSIX_COL_MAP;
    let flip = |x: F| F::ONE - x;
    let bump = |x: F| x + F::ONE;
    let cases: [Tamper; 7] = [
        ("cell result low limb (MT13)", last, m.cell_result_f32_lo, bump as fn(F) -> F),
        ("cell result high limb (MT13)", last, m.cell_result_f32_hi, bump),
        ("round-up bit (MT9)", inner, m.steps[0].round_up, flip),
        ("round slack (MT9)", inner, m.steps[1].round_slack, bump),
        ("skip flag (MT16)", inner, m.skip_flag[7], flip),
        ("skip count (MT16)", last, m.cell_skips, bump),
        ("E_CELL on one row (MT14)", inner, m.e_cell, bump),
    ];
    for (what, row, col, change) in cases {
        let mut trace = honest.clone();
        trace[col].values[row] = change(trace[col].values[row]);
        assert!(
            !constraint_violations(&program, &trace).is_empty(),
            "{what}: no arithmetic constraint sees the change"
        );
        let outcome = prove_and_verify(&program, trace);
        println!("tamper {what}: {}", outcome.describe());
        assert!(!matches!(outcome, Outcome::Verified), "{what}: tampered proof verified");
    }
}

/// What the standalone proof does not cover: forgeries that keep every arithmetic identity
/// and are stopped only by a range-check lookup, which needs the committed tables.
#[test]
fn lookup_bound_forgeries_need_the_lookup_argument() {
    let (program, a, b) = small_tile();
    let honest = polys(witness_for(&program, &a, &b).columns);
    assert!(lookup_failures(&program, &honest).is_empty());
    let m = &MATMUL_TENSIX_COL_MAP;
    let rpc = program.rows_per_cell();

    // (1) A wrong cell result: flip the final step's round-up bit and follow the identities.
    let mut wrong_result = honest.clone();
    let (_, row) = tamper_rows(&program, &honest);
    let v = view_at(&honest, row);
    let honest_word = to_u64(v.cell_result_f32_lo) | (to_u64(v.cell_result_f32_hi) << 16);
    let forged_word = forge_round_up(&mut column_slices(&mut wrong_result), row).expect("the row hosts the forgery");
    assert_ne!(honest_word as u32, forged_word);

    // (2) A forged census: declare that a cell with skipped summands skips none.
    let mut no_skips = honest.clone();
    let cell = (0..program.h * program.w)
        .find(|&cell| honest[m.cell_skips].values[(cell + 1) * rpc - 1] != F::ZERO)
        .expect("a cell with skipped summands");
    forge_no_skips(&mut column_slices(&mut no_skips), cell * rpc..(cell + 1) * rpc);

    for (what, trace, expect) in [
        ("wrong cell result via round-up", wrong_result, format!("row {row}: RC16")),
        ("skip count forged to zero", no_skips, "RC16".to_owned()),
    ] {
        assert!(
            constraint_violations(&program, &trace).is_empty(),
            "{what}: the forgery must keep the arithmetic constraints"
        );
        let failures = lookup_failures(&program, &trace);
        assert!(
            failures.iter().any(|f| f.contains(&expect)),
            "{what}: lookup mirrors report {failures:?}"
        );
        let outcome = prove_and_verify(&program, trace);
        println!("forgery {what}: {}; lookup mirrors: {}", outcome.describe(), failures[0]);
        assert!(matches!(outcome, Outcome::Verified), "{what}: {}", outcome.describe());
    }
}

// ==================================================================================================
// Measurements (ignored by default)
// ==================================================================================================

fn shape_from_env() -> (usize, usize, usize) {
    let shape = std::env::var("TENSIX_PROVE_SHAPE").unwrap_or_else(|_| "16,16,1024".to_owned());
    let dims: Vec<usize> = shape.split(',').map(|x| x.trim().parse().expect("h,w,k")).collect();
    assert_eq!(dims.len(), 3, "TENSIX_PROVE_SHAPE is h,w,k");
    (dims[0], dims[1], dims[2])
}

fn measure<T: Stark<F, D>>(device: &str, shape: (usize, usize, usize), stark: T, trace: Trace, pis: &[F], trace_s: f64) {
    let (h, w, k) = shape;
    let (rows, columns) = (trace[0].len(), trace.len());
    if std::env::var("TENSIX_PROVE_TRACE_ONLY").is_ok() {
        println!("MEASURE device={device} h={h} w={w} k={k} rows={rows} columns={columns} trace_s={trace_s:.3} (trace only)");
        return;
    }
    let stark = Standalone(stark);
    let start = Instant::now();
    let proof = prove_alone(&stark, trace, pis).expect("proving");
    let prove_s = start.elapsed().as_secs_f64();
    let start = Instant::now();
    verify_alone(&stark, &proof, pis).expect("verification");
    let verify_s = start.elapsed().as_secs_f64();
    // Serde refuses the batching nonce: size the rest and add the nonce's 8 bytes.
    let mut sized = proof.clone();
    let nonce_bytes = sized.proof.opening_proof.batching_pow_witness.take().map_or(0, |_| 8);
    let proof_bytes = bincode::serialize(&sized).expect("proof serialises").len() + nonce_bytes;
    println!(
        "MEASURE device={device} h={h} w={w} k={k} live_rows={} rows={rows} degree_bits={} columns={columns} \
         trace_s={trace_s:.3} prove_s={prove_s:.3} verify_s={verify_s:.4} proof_bytes={proof_bytes}",
        h * w * k / GROUP_WIDTH,
        rows.trailing_zeros(),
    );
}

fn transpose<const N: usize>(rows: Vec<[F; N]>) -> Trace {
    (0..N)
        .into_par_iter()
        .map(|c| PolynomialValues::new(rows.iter().map(|r| r[c]).collect()))
        .collect()
}

/// Proves and verifies one matmul table alone and prints one `MEASURE` line.
#[test]
#[ignore = "measurement; set TENSIX_PROVE_SHAPE and TENSIX_PROVE_DEVICE"]
fn standalone_proof_measurement() {
    let shape @ (h, w, k) = shape_from_env();
    let device = std::env::var("TENSIX_PROVE_DEVICE").unwrap_or_else(|_| "tensix".to_owned());
    let a = codes(h * k, 0x5EED_000A, reference::byte_realistic);
    let b = codes(w * k, 0x5EED_000B, reference::byte_realistic);
    let la = test_lambdas(h * k, LAMBDA_SEED_A);
    let lb = test_lambdas(w * k, LAMBDA_SEED_B);
    let start = Instant::now();
    match device.as_str() {
        "tensix" => {
            let program = S::new(h, w, k);
            let witness = program.generate_witness(&a, &b, &la, &lb);
            let trace_s = start.elapsed().as_secs_f64();
            let pis = witness.public_inputs;
            measure(&device, shape, program, polys(witness.columns), &pis, trace_s);
        }
        "h100" => {
            let program = MatmulStarkH100::<F, D>::new(h, w, k);
            let width = crate::v4::circuit::matmul_h100::columns::NUM_MATMUL_COLUMNS;
            let mut columns: Vec<Vec<F>> = (0..width)
                .into_par_iter()
                .map(|_| vec![F::ZERO; program.num_rows()])
                .collect();
            {
                let mut slices: Vec<&mut [F]> = columns.iter_mut().map(|c| c.as_mut_slice()).collect();
                program.generate_columns(&a, &b, &la, &lb, &mut slices);
            }
            let trace_s = start.elapsed().as_secs_f64();
            let pis = program.public_inputs();
            measure(&device, shape, program, polys(columns), &pis, trace_s);
        }
        "b200" => {
            // B200 has no direct fill upstream: row-major fill, then a transpose, as the driver does.
            let program = MatmulStarkB200::<F, D>::new(h, w, k);
            let (rows, pis) = program.generate_trace(&a, &b, &la, &lb);
            let trace = transpose(rows);
            let trace_s = start.elapsed().as_secs_f64();
            measure(&device, shape, program, trace, &pis, trace_s);
        }
        other => panic!("unknown TENSIX_PROVE_DEVICE {other}"),
    }
}

/// An honest trace of the chosen shape: replay, census, every constraint, every lookup.
/// `TENSIX_PROVE_FAMILY` (0..7, default 0) selects the operand family of the random tiles.
#[test]
#[ignore = "scale check; set TENSIX_PROVE_SHAPE"]
fn large_trace_is_honest() {
    let (h, w, k) = shape_from_env();
    let family: usize = std::env::var("TENSIX_PROVE_FAMILY").map_or(0, |f| f.parse().expect("family index"));
    assert!(family < FAMILIES);
    let program = S::new(h, w, k);
    let mut rng = SplitMix64(0x5EED_000A + family as u64);
    let a: Vec<u8> = (0..h * k).map(|_| family_byte(family, rng.next())).collect();
    let b: Vec<u8> = (0..w * k).map(|_| family_byte(family, rng.next())).collect();
    let start = Instant::now();
    let TensixWitness { columns, fill, .. } = witness_for(&program, &a, &b);
    let fill_s = start.elapsed().as_secs_f64();
    let counts = trace_counts(&columns);
    let trace = polys(columns);
    let rows = trace[0].len();
    println!(
        "SCALE h={h} w={w} k={k} family={family} rows={rows} fill_s={fill_s:.3} lookups={} out_of_domain={}",
        counts.total(),
        counts.out_of_domain
    );
    assert_eq!(counts.out_of_domain, 0);
    check_fill_outputs(&program, &a, &b, &fill, &trace);
    let bad = constraint_violations(&program, &trace);
    assert!(bad.is_empty(), "constraint rows {:?}", &bad[..bad.len().min(8)]);
    let failures = lookup_failures(&program, &trace);
    assert!(failures.is_empty(), "{:?}", &failures[..failures.len().min(8)]);
    if rows <= 1 << 17 {
        assert_eq!(counts, inventory_counts(&program, &trace), "multiplicities");
    }
    println!("SCALE ok: replay, census, constraints and lookups on {rows} rows");
}
