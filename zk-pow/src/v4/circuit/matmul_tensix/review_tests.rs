//! Adversarial regression tests: repaired dishonest witnesses against the constraints, the committed
//! tables, an operand-channel mirror and an independent transcription of the PIP (`spec`).
//!
//! Each `rN` test runs reduced by default; its `_full` form is `#[ignore]`d (run in release).

use core::borrow::{Borrow, BorrowMut};
use std::collections::BTreeMap;
use std::sync::OnceLock;

use plonky2::field::goldilocks_field::GoldilocksField;
use plonky2::field::polynomial::PolynomialValues;
use plonky2::field::types::{Field, PrimeField64};
use starky::constraint_consumer::ConstraintConsumer;
use starky::evaluation_frame::{StarkEvaluationFrame, StarkFrame};
use starky::lookup::Column;
use starky::stark::Stark;

use super::columns::*;
use super::ctl::matmul_tensix_lut_lookups;
use super::stark::*;
use crate::v4::circuit::luts::ctl::LutLookup;
use crate::v4::circuit::luts::tensix::TENSIX_REJECT_EXPONENT;
use crate::v4::circuit::luts::{LutTable, TENSIX_MATMUL_LUT_TABLES, lut_precommitted_values, lut_slot_layout, num_slots};

const D: usize = 2;
type F = GoldilocksField;
type S = MatmulStarkTensix<F, D>;
type Row = [F; NUM_MATMUL_TENSIX_COLUMNS];
type View = MatmulTensixColumnsView<F>;
const PRIME: i128 = 0xFFFF_FFFF_0000_0001;

fn fi(v: i128) -> F {
    F::from_canonical_u64(v.rem_euclid(PRIME) as u64)
}
fn fu(x: F) -> u64 {
    x.to_canonical_u64()
}

// ==================================================================================================
// Independent transcription of the PIP (DECODE / STEP / CELL / census); shares no code with the AIR.
// ==================================================================================================
mod spec {
    /// DECODE: None = ZERO, Some((s, q, E)).
    pub fn decode(x: u8) -> Option<(i128, i128, i128)> {
        assert!(x != 0x7F && x != 0xFF, "REJECT");
        let s = (x >> 7) as i128;
        let e = ((x >> 3) & 15) as i128;
        let m = (x & 7) as i128;
        if e == 0 && m == 0 {
            return None;
        }
        if e >= 1 {
            Some((s, 8 + m, e - 7))
        } else {
            let p = if m >= 4 {
                2
            } else if m >= 2 {
                1
            } else {
                0
            };
            Some((s, m << (3 - p), p - 9))
        }
    }

    pub fn floor_log2(x: i128) -> i128 {
        assert!(x > 0);
        127 - x.leading_zeros() as i128
    }

    /// (X_L, S_L, M_L) of one lane.
    pub fn lane(a: &[u8], b: &[u8]) -> (i128, i128, Option<i128>) {
        let live: Vec<_> = (0..8).filter_map(|j| Some((decode(a[j])?, decode(b[j])?))).collect();
        if live.is_empty() {
            return (0, 0, None);
        }
        let m_l = live.iter().map(|(da, db)| da.2 + db.2).max().unwrap();
        let mut s_l = 0i128;
        for (da, db) in &live {
            let p = 16 * da.1 * db.1;
            let s = m_l - (da.2 + db.2);
            let a_j = if s == 0 {
                p
            } else {
                (p + (1i128 << (s - 1))).div_euclid(1i128 << s)
            };
            s_l += if da.0 != db.0 { -a_j } else { a_j };
        }
        (m_l + 127, s_l, Some(m_l))
    }

    pub fn step(acc: u32, a: &[u8], b: &[u8]) -> u32 {
        let (x0, s0, _) = lane(&a[0..8], &b[0..8]);
        let (x1, s1, _) = lane(&a[8..16], &b[8..16]);
        let de = ((acc >> 23) & 0xFF) as i128;
        let (d, ds) = if de == 0 {
            (0i128, 0)
        } else {
            ((1i128 << 23) + (acc & 0x7F_FFFF) as i128, (acc >> 31) as i128)
        };
        let x = x0.max(x1).max(de);
        if x == 0 {
            return 0;
        }
        let round = |v: i128, n: i128| {
            if n == 0 {
                v
            } else {
                (v + (1i128 << (n - 1))).div_euclid(1i128 << n)
            }
        };
        let u0 = round(s0 << 13, (x - x0).min(31));
        let u1 = round(s1 << 13, (x - x1).min(31));
        let w = round(d, (x - de).min(31));
        let wp = if ds == 1 && de != 0 { -w } else { w };
        let v = u0 + u1 + wp;
        if v == 0 {
            return 0;
        }
        let sgn = (v < 0) as u32;
        let mg = v.abs();
        let t = floor_log2(mg);
        let mut r = x + t - 23;
        let mut f;
        if t <= 23 {
            f = mg << (23 - t);
        } else {
            f = (mg + (1i128 << (t - 24))).div_euclid(1i128 << (t - 23));
            if f == 1 << 24 {
                f = 1 << 23;
                r += 1;
            }
        }
        if r <= 0 {
            return 0;
        }
        if r >= 255 {
            return (sgn << 31) | 0x7F80_0000;
        }
        (sgn << 31) | ((r as u32) << 23) | (f - (1 << 23)) as u32
    }

    /// CELL: final value and the accumulator after every step.
    pub fn cell(a: &[u8], b: &[u8]) -> (u32, Vec<u32>) {
        let mut acc = 0u32;
        let mut partials = Vec::new();
        for g in 0..a.len() / 16 {
            acc = step(acc, &a[16 * g..16 * g + 16], &b[16 * g..16 * g + 16]);
            partials.push(acc);
        }
        (acc, partials)
    }

    /// Census of one cell: (E_GRID per lane, 0 = nothing skippable; skip count).
    pub fn census(a: &[u8], b: &[u8], la: &[u64], lb: &[u64]) -> (Vec<u64>, u64) {
        let k = a.len();
        let (_, partials) = cell(a, b);
        let mut e_m: Option<i128> = None;
        for u in 0..k {
            if let (Some(da), Some(db)) = (decode(a[u]), decode(b[u])) {
                // |product| = qa*qb * 2^(Ea + Eb - 6)
                let e = floor_log2(da.1 * db.1) + da.2 + db.2 - 6;
                e_m = Some(e_m.map_or(e, |x: i128| x.max(e)));
            }
        }
        for &p in &partials {
            let r = ((p >> 23) & 0xFF) as i128;
            if p & 0x7FFF_FFFF != 0 {
                assert!(r != 0, "subnormal accumulator");
                let e = r - 127;
                e_m = Some(e_m.map_or(e, |x: i128| x.max(e)));
            }
        }
        let mut grids = Vec::new();
        let mut count = 0u64;
        for m in 0..k / 8 {
            let (_, _, m_l) = lane(&a[8 * m..8 * m + 8], &b[8 * m..8 * m + 8]);
            let q = [m_l.map(|x| x - 10), e_m.map(|x| x - 18)].into_iter().flatten().max();
            let grid = q.map_or(0u64, |q| (q + 157) as u64);
            grids.push(grid);
            for u in 8 * m..8 * m + 8 {
                if q.is_some() && la[u] + lb[u] < 128 * grid + 45952 {
                    count += 1;
                }
            }
        }
        (grids, count)
    }
}

// ==================================================================================================
// The committed tables as a lookup oracle: every looked tuple of every slot and padded row.
// ==================================================================================================

/// One table's looked tuples, indexed densely by the packed key.
struct CommittedTable {
    num_keys: usize,
    num_values: usize,
    present: Vec<bool>,
    values: Vec<u64>,
}

impl CommittedTable {
    fn build(table: LutTable) -> Self {
        let block: Vec<PolynomialValues<F>> = lut_precommitted_values::<F>(table)
            .into_iter()
            .map(PolynomialValues::new)
            .collect();
        let mut tuples: Vec<Vec<u64>> = Vec::new();
        let mut num_keys = 0;
        for slot in 0..num_slots(table) {
            let layout = lut_slot_layout::<F>(table, slot);
            num_keys = layout.key_columns.len();
            let looked = layout.looked_columns();
            for row in 0..block[0].len() {
                tuples.push(looked.iter().map(|c| fu(c.eval_table(&block, row, &[]))).collect());
            }
        }
        assert!((1..=2).contains(&num_keys), "{table:?}");
        let num_values = tuples[0].len() - num_keys;
        let len = tuples
            .iter()
            .map(|t| Self::pack(num_keys, &t[..num_keys]).expect("committed key"))
            .max()
            .unwrap()
            + 1;
        let mut out = Self {
            num_keys,
            num_values,
            present: vec![false; len],
            values: vec![0; len * num_values],
        };
        for t in &tuples {
            let i = Self::pack(num_keys, &t[..num_keys]).unwrap();
            let slot = &mut out.values[i * num_values..(i + 1) * num_values];
            if out.present[i] {
                assert_eq!(slot, &t[num_keys..], "{table:?}: one key, two value tuples");
            }
            out.present[i] = true;
            slot.copy_from_slice(&t[num_keys..]);
        }
        out
    }

    fn pack(num_keys: usize, keys: &[u64]) -> Option<usize> {
        match num_keys {
            1 => (keys[0] < 1 << 32).then_some(keys[0] as usize),
            _ => (keys[0] < 1 << 16 && keys[1] < 1 << 16).then_some((keys[0] | (keys[1] << 16)) as usize),
        }
    }

    fn get(&self, keys: &[u64]) -> Option<&[u64]> {
        let i = Self::pack(self.num_keys, keys)?;
        (i < self.present.len() && self.present[i]).then(|| &self.values[i * self.num_values..(i + 1) * self.num_values])
    }

    fn serves(&self, keys: &[u64], values: &[u64]) -> bool {
        keys.len() == self.num_keys && self.get(keys) == Some(values)
    }
}

fn committed(table: LutTable) -> &'static CommittedTable {
    static TABLES: OnceLock<Vec<CommittedTable>> = OnceLock::new();
    let tables = TABLES.get_or_init(|| TENSIX_MATMUL_LUT_TABLES.iter().map(|&t| CommittedTable::build(t)).collect());
    let i = TENSIX_MATMUL_LUT_TABLES
        .iter()
        .position(|&t| t == table)
        .expect("table the AIR reads");
    &tables[i]
}

/// A lookup expression of degree at most 2 in one row's columns.
struct Quadratic {
    constant: F,
    linear: Vec<(usize, F)>,
    products: Vec<(usize, usize, F)>,
}

impl Quadratic {
    /// Reads the coefficients off `eval` at row 0 of a two-row table, then checks the result on
    /// random rows (so a higher-degree or next-row term cannot be compiled silently).
    fn compile(eval: impl Fn(&[PolynomialValues<F>]) -> F, rng: &mut Rng) -> Self {
        let n = NUM_MATMUL_TENSIX_COLUMNS;
        let mut table: Vec<PolynomialValues<F>> = (0..n).map(|_| PolynomialValues::new(vec![F::ZERO; 2])).collect();
        let mut at = |assign: &[(usize, F)]| {
            assign.iter().for_each(|&(c, v)| table[c].values[0] = v);
            let out = eval(&table);
            assign.iter().for_each(|&(c, _)| table[c].values[0] = F::ZERO);
            out
        };
        let f0 = at(&[]);
        // The support: columns whose change moves the value at a random point.
        let point: Vec<(usize, F)> = (0..n).map(|c| (c, F::from_canonical_u64(rng.next() >> 1))).collect();
        let base = at(&point);
        let support: Vec<usize> = (0..n)
            .filter(|&c| {
                let mut moved = point.clone();
                moved[c].1 += F::ONE;
                at(&moved) != base
            })
            .collect();
        let (one, two) = (F::ONE, F::TWO);
        let mut out = Self {
            constant: f0,
            linear: Vec::new(),
            products: Vec::new(),
        };
        for (x, &i) in support.iter().enumerate() {
            let (f1, f2) = (at(&[(i, one)]), at(&[(i, two)]));
            let square = (f2 - two * f1 + f0) / two;
            out.linear.push((i, f1 - f0 - square));
            if square != F::ZERO {
                out.products.push((i, i, square));
            }
            for &j in &support[x + 1..] {
                let k = at(&[(i, one), (j, one)]) - f1 - at(&[(j, one)]) + f0;
                if k != F::ZERO {
                    out.products.push((i, j, k));
                }
            }
        }
        for _ in 0..3 {
            for col in table.iter_mut() {
                col.values = vec![F::from_canonical_u64(rng.next() >> 1), F::from_canonical_u64(rng.next() >> 1)];
            }
            let row: Vec<F> = table.iter().map(|c| c.values[0]).collect();
            assert_eq!(
                eval(&table),
                out.eval(&row),
                "lookup expression is not quadratic in the current row"
            );
        }
        out
    }

    fn eval(&self, row: &[F]) -> F {
        let linear = self.linear.iter().fold(self.constant, |acc, &(c, k)| acc + k * row[c]);
        self.products.iter().fold(linear, |acc, &(i, j, k)| acc + k * row[i] * row[j])
    }
}

/// The lookup inventory as compiled expressions, in inventory order.
struct CompiledLookup {
    table: LutTable,
    filter: Quadratic,
    keys: Vec<Quadratic>,
    values: Vec<Quadratic>,
}

fn compiled_lookups() -> &'static [CompiledLookup] {
    static COMPILED: OnceLock<Vec<CompiledLookup>> = OnceLock::new();
    COMPILED.get_or_init(|| {
        let mut rng = Rng(5);
        let lin = |c: &Column<F>, rng: &mut Rng| Quadratic::compile(|t| c.eval_table(t, 0, &[]), rng);
        matmul_tensix_lut_lookups::<F>()
            .iter()
            .map(|l| CompiledLookup {
                table: l.table,
                filter: Quadratic::compile(|t| l.filter.eval_table(t, 0, &[]), &mut rng),
                keys: l.keys.iter().map(|c| lin(c, &mut rng)).collect(),
                values: l.values.iter().map(|c| lin(c, &mut rng)).collect(),
            })
            .collect()
    })
}

// ==================================================================================================
// RNG and operand families
// ==================================================================================================
#[derive(Clone)]
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn coin(&mut self) -> bool {
        self.next() & 1 == 1
    }
}

fn valid(b: u8) -> u8 {
    if b & 0x7F == 0x7F { b ^ 1 } else { b }
}

/// One operand row of length k for `family`; `side` 0 = A, 1 = B.
fn family_row(family: usize, k: usize, side: usize, rng: &mut Rng) -> Vec<u8> {
    let mut v = vec![0u8; k];
    let salt = rng.next();
    for j in 0..k {
        let x = rng.next();
        let code = |e: u64| valid(((((x >> 19) & 1) << 7) | (e << 3) | ((x >> 16) & 7)) as u8);
        v[j] = match family {
            // uniform bytes
            0 => valid(x as u8),
            // realistic: exponents 9..14 with a few small
            1 => {
                let e = if x % 100 < 8 { 4 } else { 9 + (x >> 8) % 6 };
                ((((x >> 19) & 1) << 7) | (e << 3) | ((x >> 16) & 7)) as u8
            }
            // sparse: 25 % zeros of either sign
            2 => {
                if x.is_multiple_of(4) {
                    if (x >> 2) & 1 == 1 { 0x80 } else { 0 }
                } else {
                    valid((x >> 8) as u8)
                }
            }
            // large then small: lane terms shifted under the accumulator
            3 => code(if j < k / 4 { 13 + (x >> 8) % 3 } else { 1 + (x >> 8) % 6 }),
            // small then large: accumulator shifted under the lanes
            4 => code(if j < k / 2 { (x >> 8) % 5 } else { 10 + (x >> 8) % 6 }),
            // very sparse: 90 % zeros
            5 => {
                if !x.is_multiple_of(10) {
                    0
                } else {
                    valid((x >> 8) as u8)
                }
            }
            // powers of two and few mantissas: exact ties are frequent
            6 => {
                let e = (x >> 8) % 16;
                let m = if (x >> 20).is_multiple_of(4) { (x >> 16) & 7 } else { 0 };
                valid(((((x >> 19) & 1) << 7) | (e << 3) | m) as u8)
            }
            // cancellation: pairs (j, j+1) of equal magnitude; A flips the sign of the second
            7 => {
                if j % 2 == 1 && !rng.next().is_multiple_of(4) {
                    if side == 0 { v[j - 1] ^ 0x80 } else { v[j - 1] }
                } else {
                    code(6 + (x >> 8) % 6)
                }
            }
            // lane-block scales: each 8-lane has its own exponent
            8 => code(((j / 8) as u64 * 7 + (side as u64) * 3) % 14 + (x >> 8) % 2),
            // step cancel: in even 32-blocks the second step is the exact negative of the first
            10 => {
                if j % 32 >= 16 && (j / 32) % 2 == 0 {
                    if side == 0 {
                        if v[j - 16] != 0 { v[j - 16] ^ 0x80 } else { 0 }
                    } else {
                        v[j - 16]
                    }
                } else if side == 0 {
                    if x.is_multiple_of(5) { code(6 + (x >> 8) % 5) } else { 0 }
                } else {
                    code(6 + (x >> 8) % 4)
                }
            }
            // carry: lane 0 sums to 2^25 or 2^26 units, lane 1 contributes -1 unit (or +1)
            11 => {
                let pos = j % 16;
                if side == 1 {
                    if pos < 8 {
                        0x70
                    } else if pos == 8 {
                        0x38
                    } else {
                        0
                    }
                } else {
                    // block parameters from a hash of the block index, constant inside it
                    let hsh = (j as u64 / 16).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ ((k as u64) << 32) ^ salt;
                    let hsh = (hsh ^ (hsh >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                    let n = [4usize, 8, 4, 8, 2, 1][(hsh >> 8) as usize % 6];
                    let sg = (((hsh >> 20) & 1) as u8) << 7;
                    let tail = [0x81u8, 0x01, 0x81, 0x00, 0x82][(hsh >> 24) as usize % 5];
                    if pos < n {
                        0x70 ^ sg
                    } else if pos == 8 {
                        if tail == 0 { 0 } else { tail ^ sg }
                    } else {
                        0
                    }
                }
            }
            _ => 0,
        };
    }
    v
}

// ==================================================================================================
// Context: one honest trace plus the checkers
// ==================================================================================================
struct Ctx {
    name: String,
    program: S,
    a: Vec<u8>,
    b: Vec<u8>,
    la: Vec<u64>,
    lb: Vec<u64>,
    rows: Vec<Row>,
    pis: [F; NUM_MATMUL_PUBLIC_INPUTS],
    lookups: Vec<LutLookup<F>>,
    /// Honest events per live row.
    row_events: Vec<Events>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Reject {
    Constraint,
    Lookup(usize),
    Operand,
}

impl Ctx {
    #[allow(clippy::too_many_arguments)]
    fn new(name: &str, h: usize, w: usize, k: usize, fam_a: usize, fam_b: usize, seed: u64, lambda_mode: u8) -> Self {
        let mut rng = Rng(seed);
        let program = S::new(h, w, k);
        let mut a = Vec::new();
        for r in 0..h {
            // family 9: every third row all zero, the others uniform
            if fam_a == 9 && r % 3 == 0 {
                a.extend(vec![0u8; k]);
            } else {
                a.extend(family_row(if fam_a == 9 { 0 } else { fam_a }, k, 0, &mut rng));
            }
        }
        let mut b = Vec::new();
        for _ in 0..w {
            b.extend(family_row(if fam_b == 9 { 0 } else { fam_b }, k, 1, &mut rng));
        }
        let lam = |rng: &mut Rng| match lambda_mode {
            0 => 26_000 + rng.below(12_000),
            1 => 12_928 + rng.below(41_280),
            _ => 30_000 + rng.below(4_000),
        };
        let la: Vec<u64> = (0..h * k).map(|_| lam(&mut rng)).collect();
        let lb: Vec<u64> = (0..w * k).map(|_| lam(&mut rng)).collect();
        let (rows, pis) = program.generate_trace(&a, &b, &la, &lb);
        let mut ctx = Ctx {
            name: name.to_owned(),
            program,
            a,
            b,
            la,
            lb,
            rows,
            pis,
            lookups: matmul_tensix_lut_lookups::<F>(),
            row_events: Vec::new(),
        };
        let mut events = Vec::new();
        for cell in 0..ctx.cells() {
            witness_cell(&ctx, cell, None, Some(&mut events));
        }
        ctx.row_events = events;
        ctx
    }

    fn rpc(&self) -> usize {
        self.program.rows_per_cell()
    }
    fn cells(&self) -> usize {
        self.program.h * self.program.w
    }

    fn frame_bad(&self, i: usize, lv: &Row, nv: &Row) -> bool {
        let n = self.rows.len();
        let frame = StarkFrame::from_values(lv, nv, &self.pis);
        let mut consumer = ConstraintConsumer::new(
            vec![
                F::from_canonical_u64(0x1234_5678_9ABC_DEF1),
                F::from_canonical_u64(0x0FED_CBA9_8765_4321),
            ],
            F::from_bool(i != n - 1),
            F::from_bool(i == 0),
            F::from_bool(i == n - 1),
        );
        self.program.eval_packed_generic(&frame, &mut consumer);
        consumer.accumulators().into_iter().any(|acc| acc != F::ZERO)
    }

    /// Indices of the lookups of `row` the committed tables do not serve (0/1 filters only).
    fn lookup_failures(&self, row: &Row, first_only: bool) -> Vec<usize> {
        let mut failures = Vec::new();
        for (n, l) in compiled_lookups().iter().enumerate() {
            let filter = l.filter.eval(row);
            if filter == F::ZERO {
                continue;
            }
            let keys: Vec<u64> = l.keys.iter().map(|c| fu(c.eval(row))).collect();
            let values: Vec<u64> = l.values.iter().map(|c| fu(c.eval(row))).collect();
            if filter != F::ONE || !committed(l.table).serves(&keys, &values) {
                failures.push(n);
                if first_only {
                    break;
                }
            }
        }
        failures
    }

    fn lookup_bad(&self, row: &Row) -> Option<usize> {
        self.lookup_failures(row, true).first().copied()
    }

    /// Native mirror of the operand CTL: on non-padding rows each of the 16 + 16 tuples
    /// `(BASE + 32*CELL_STEP + 2i, c_2i + 256 c_2i+1, lambda_2i, lambda_2i+1)` is an InputQuant tuple.
    fn operand_bad(&self, row: &Row) -> bool {
        let v: &View = row.borrow();
        if v.is_padding == F::ONE {
            return false;
        }
        let hk = (self.program.h * self.program.k) as u64;
        let byte = F::from_canonical_u64(256);
        for (base, codes, lambdas, src, lsrc, off) in [
            (
                v.operand_index_base_a,
                &v.operand_codes_a,
                &v.lambda_a,
                &self.a,
                &self.la,
                0u64,
            ),
            (v.operand_index_base_b, &v.operand_codes_b, &v.lambda_b, &self.b, &self.lb, hk),
        ] {
            for i in 0..GROUP_WIDTH / 2 {
                let key = fu(base + v.cell_step * F::from_canonical_u64(32) + F::from_canonical_u64(2 * i as u64));
                if key < off || key - off >= src.len() as u64 - 1 || !(key - off).is_multiple_of(2) {
                    return true;
                }
                let idx = (key - off) as usize;
                let want = F::from_canonical_u8(src[idx]) + byte * F::from_canonical_u8(src[idx + 1]);
                if codes[2 * i] + byte * codes[2 * i + 1] != want
                    || lambdas[2 * i] != F::from_canonical_u64(lsrc[idx])
                    || lambdas[2 * i + 1] != F::from_canonical_u64(lsrc[idx + 1])
                {
                    return true;
                }
            }
        }
        false
    }

    /// Checks the rows of `cell` replaced by `new_rows` (every frame touching them, their lookups
    /// and operand tuples), starting at `first`, the row most likely to fail.
    fn check_cell(&self, cell: usize, first: usize, new_rows: &[Row]) -> Result<(), Reject> {
        let n = self.rows.len();
        let rpc = self.rpc();
        let base = cell * rpc;
        let get = |i: usize| -> &Row {
            if i >= base && i < base + rpc {
                &new_rows[i - base]
            } else {
                &self.rows[i]
            }
        };
        let first = first.min(rpc - 1);
        let order = std::iter::once(first).chain((0..rpc).filter(|&j| j != first));
        for j in order {
            let r = &new_rows[j];
            if let Some(l) = self.lookup_bad(r) {
                return Err(Reject::Lookup(l));
            }
            if self.operand_bad(r) {
                return Err(Reject::Operand);
            }
            let i = base + j;
            if self.frame_bad(i, get(i), get((i + 1) % n)) {
                return Err(Reject::Constraint);
            }
        }
        let prev = (base + n - 1) % n;
        if self.frame_bad(prev, get(prev), get(base)) {
            return Err(Reject::Constraint);
        }
        Ok(())
    }

    /// Checks one replaced row at global index `i`.
    fn check_row(&self, i: usize, row: &Row) -> Result<(), Reject> {
        let n = self.rows.len();
        let prev = (i + n - 1) % n;
        if self.frame_bad(prev, &self.rows[prev], row) || self.frame_bad(i, row, &self.rows[(i + 1) % n]) {
            return Err(Reject::Constraint);
        }
        if let Some(l) = self.lookup_bad(row) {
            return Err(Reject::Lookup(l));
        }
        if self.operand_bad(row) {
            return Err(Reject::Operand);
        }
        Ok(())
    }

    fn cell_operands(&self, cell: usize) -> (&[u8], &[u8], &[u64], &[u64]) {
        let (w, k) = (self.program.w, self.program.k);
        let (r, c) = (cell / w, cell % w);
        (
            &self.a[r * k..(r + 1) * k],
            &self.b[c * k..(c + 1) * k],
            &self.la[r * k..(r + 1) * k],
            &self.lb[c * k..(c + 1) * k],
        )
    }

    fn honest_rows(&self, cell: usize) -> &[Row] {
        let rpc = self.rpc();
        &self.rows[cell * rpc..(cell + 1) * rpc]
    }
}

// ==================================================================================================
// Dishonest witness generator: one cell from the constraint list, with prover decisions overridable
// at one row and every dependent column repaired. Independent of the AIR's filler.
// ==================================================================================================
#[derive(Clone, Copy, Default, Debug)]
struct TermOv {
    /// 0 honest, 1 double, 2 half
    p_mode: u8,
    /// 0 honest (floor of half-up), 1 other choice at an exact tie, 2 truncate toward zero,
    /// 3 half away from zero, 4 half toward -inf, 5 floor, 6 ceil
    y_mode: u8,
    y_delta: i128,
    /// alias of the scaled high limb: hi += j*(p-1)/8, optionally compensated in lo
    alias_hi: i128,
    alias_comp: bool,
    r_alias: i128,
}

#[derive(Clone, Default, Debug)]
struct Ov {
    row: usize,
    anchor_set: [Option<i128>; 4],
    anchor_second: [bool; 4],
    anchor_delta: [i128; 4],
    live_set: [Option<bool>; 4],
    live_flip: [bool; 4],
    a_delta: Option<(usize, i128)>,
    e_delta: Option<(usize, i128)>,
    binade_delta: Option<(usize, i128)>,
    att_delta: Option<(usize, usize)>,
    x_set: [Option<i128>; 2],
    x_pick: [Option<u8>; 2],
    x_delta: [i128; 2],
    terms: [TermOv; 6],
    sign: [Option<bool>; 2],
    sign_flip: [bool; 2],
    z: [Option<bool>; 2],
    z_flip: [bool; 2],
    z_abs_zero: [bool; 2],
    width_set: [Option<i128>; 2],
    width_delta: [i128; 2],
    q_delta: [i128; 2],
    ru: [Option<bool>; 2],
    ru_flip: [bool; 2],
    ru_tie_down: [bool; 2],
    ru_even: [bool; 2],
    c: [Option<bool>; 2],
    c_flip: [bool; 2],
    out_exp_delta: [i128; 2],
    out_sig_delta: [i128; 2],
    out_sign_flip: [bool; 2],
    inv_garbage: [bool; 2],
    acc_in_delta: [i128; 3],
    result_delta: i128,
    e_cell_delta: i128,
    e_cell_row_delta: i128,
    nz_set: Option<bool>,
    grid_delta: [i128; 4],
    skip_clear: Option<usize>,
    skip_clear_all: bool,
    cell_skips_delta: i128,
    swap: Option<(usize, usize, bool)>,
}

impl Ov {
    fn at(row: usize) -> Self {
        Ov {
            row,
            ..Default::default()
        }
    }
}

fn split16(v: i128) -> (F, F) {
    let f = fu(fi(v));
    (F::from_canonical_u64(f & 0xFFFF), F::from_canonical_u64(f >> 16))
}

struct TermOut {
    p: i128,
    y: i128,
    r: i128,
    tie: bool,
    inexact: bool,
}

fn term(x: i128, n: i128, ov: &TermOv) -> TermOut {
    let mut p: i128 = if (0..=255).contains(&n) {
        tensix_shift_power(n as u64) as i128
    } else {
        1i128 << n.unsigned_abs().min(29)
    };
    match ov.p_mode {
        1 => p *= 2,
        2 => p = (p / 2).max(1),
        _ => {}
    }
    let num = 2 * x + p;
    let honest = num.div_euclid(2 * p);
    let rem = num.rem_euclid(2 * p);
    let tie = p >= 2 && rem == 0;
    let inexact = p >= 2 && rem != p;
    let y = match ov.y_mode {
        1 => {
            if tie {
                honest - 1
            } else {
                honest
            }
        }
        2 => x / p,
        3 => x.signum() * (2 * x.abs() + p).div_euclid(2 * p),
        4 => -((2 * (-x) + p).div_euclid(2 * p)),
        5 => x.div_euclid(p),
        6 => -((-x).div_euclid(p)),
        _ => honest,
    } + ov.y_delta;
    TermOut {
        p,
        y,
        r: num - 2 * p * y,
        tie,
        inexact,
    }
}

fn fill_term_cols(view: &mut TermView<F>, t: &TermOut, ov: &TermOv) {
    view.shift_power = fi(t.p);
    let (mut lo, mut hi) = split16(t.y + (1i128 << 28));
    if ov.alias_hi != 0 {
        hi += fi(ov.alias_hi * ((PRIME - 1) / 8));
        if ov.alias_comp {
            lo += fi(ov.alias_hi * (1 << 13));
        }
    }
    view.value_lo = lo;
    view.value_hi = hi;
    let (mut lo, mut hi) = split16(t.r);
    if ov.r_alias != 0 {
        hi += fi(ov.r_alias * ((PRIME - 1) / 4));
        lo += fi(ov.r_alias * (1 << 14));
    }
    view.remainder_lo = lo;
    view.remainder_hi = hi;
    let (lo, hi) = split16(2 * t.p - 1 - t.r);
    view.remainder_bound_lo = lo;
    view.remainder_bound_hi = hi;
}

#[derive(Default, Clone, Copy, Debug)]
struct Events {
    lane_tie: u64,
    acc_tie: u64,
    /// Lane or accumulator terms that round away low bits.
    inexact_term: u64,
    final_tie: u64,
    carry: u64,
    /// Steps whose sum cancels to zero from non-zero inputs.
    cancelled_step: u64,
    empty_lane: u64,
    cancelled_live_lane: u64,
    vanish: u64,
    product_tie: u64,
    x_from_acc: u64,
    x_from_lane: u64,
    steps: u64,
    negative_out: u64,
}

impl Events {
    fn add(&mut self, o: &Events) {
        self.lane_tie += o.lane_tie;
        self.acc_tie += o.acc_tie;
        self.inexact_term += o.inexact_term;
        self.final_tie += o.final_tie;
        self.carry += o.carry;
        self.cancelled_step += o.cancelled_step;
        self.empty_lane += o.empty_lane;
        self.cancelled_live_lane += o.cancelled_live_lane;
        self.vanish += o.vanish;
        self.product_tie += o.product_tie;
        self.x_from_acc += o.x_from_acc;
        self.x_from_lane += o.x_from_lane;
        self.steps += o.steps;
        self.negative_out += o.negative_out;
    }

    /// Whether the row holds a tie, a carry or a cancellation.
    fn special(&self) -> bool {
        self.lane_tie + self.acc_tie + self.final_tie + self.carry + self.cancelled_step + self.cancelled_live_lane > 0
    }
}

/// Per row: claimed anchors, binades, step (out exponent, zero flag).
type CensusRow = ([i128; 4], [i128; 32], [(i128, bool); 2]);

fn bitlen(x: i128) -> i128 {
    128 - x.leading_zeros() as i128
}

/// Returns the cell's rows; pushes one honest-statistics entry per row into `events` if given.
fn witness_cell(ctx: &Ctx, cell: usize, ov_in: Option<&Ov>, mut events: Option<&mut Vec<Events>>) -> Vec<Row> {
    let rpc = ctx.rpc();
    let (a, b, la, lb) = ctx.cell_operands(cell);
    let none = Ov::at(usize::MAX);
    let cell_ov = ov_in.unwrap_or(&none);
    let mut out_rows: Vec<Row> = Vec::with_capacity(rpc);
    let mut acc: (i128, i128, i128) = (0, 0, 0);
    let mut census_in: Vec<CensusRow> = Vec::new();
    for j in 0..rpc {
        let mut ev = Events::default();
        let ov = if cell_ov.row == j { cell_ov } else { &none };
        let honest: &View = ctx.rows[cell * rpc + j].borrow();
        let mut row: Row = [F::ZERO; NUM_MATMUL_TENSIX_COLUMNS];
        let v: &mut View = row.borrow_mut();
        v.is_cell_final = honest.is_cell_final;
        v.is_padding = honest.is_padding;
        v.cell_step = honest.cell_step;
        v.cell_step_inv = honest.cell_step_inv;
        v.out_row = honest.out_row;
        v.out_col = honest.out_col;
        v.padding_onset_inv = honest.padding_onset_inv;
        v.operand_index_base_a = honest.operand_index_base_a;
        v.operand_index_base_b = honest.operand_index_base_b;
        v.col_carry = honest.col_carry;
        v.col_carry_inv = honest.col_carry_inv;

        let mut ca: Vec<u8> = a[j * 32..j * 32 + 32].to_vec();
        let mut cb: Vec<u8> = b[j * 32..j * 32 + 32].to_vec();
        let mut lam_a: Vec<u64> = la[j * 32..j * 32 + 32].to_vec();
        let mut lam_b: Vec<u64> = lb[j * 32..j * 32 + 32].to_vec();
        if let Some((x, y, with_lambda)) = ov.swap {
            ca.swap(x, y);
            cb.swap(x, y);
            if with_lambda {
                lam_a.swap(x, y);
                lam_b.swap(x, y);
            }
        }
        let mut e = [0i128; 32];
        let mut binade = [0i128; 32];
        for i in 0..32 {
            let (_, ex, _, _, bn) = tensix_align_row(ca[i], cb[i], 0);
            e[i] = ex as i128;
            binade[i] = bn as i128;
            v.operand_codes_a[i] = F::from_canonical_u8(ca[i]);
            v.operand_codes_b[i] = F::from_canonical_u8(cb[i]);
            v.lambda_a[i] = F::from_canonical_u64(lam_a[i]);
            v.lambda_b[i] = F::from_canonical_u64(lam_b[i]);
        }
        let mut anchor = [0i128; 4];
        let mut live = [false; 4];
        let mut sums = [0i128; 4];
        let mut e_col = e;
        if let Some((i, d)) = ov.e_delta {
            e_col[i] += d;
        }
        let mut bin_col = binade;
        if let Some((i, d)) = ov.binade_delta {
            bin_col[i] += d;
        }
        for l in 0..4 {
            let es = &e[8 * l..8 * l + 8];
            let top = *es.iter().max().unwrap();
            let second = es.iter().copied().filter(|&x| x != top).max().unwrap_or(0);
            anchor[l] = ov.anchor_set[l].unwrap_or(if ov.anchor_second[l] { second } else { top }) + ov.anchor_delta[l];
            live[l] = ov.live_set[l].unwrap_or(anchor[l] != 0) ^ ov.live_flip[l];
            if top == 0 {
                ev.empty_lane += 1;
            }
            for i in 8 * l..8 * l + 8 {
                let shift = (anchor[l] - e[i]).clamp(0, 35) as u64;
                let (mut al, _, _, _, _) = tensix_align_row(ca[i], cb[i], shift);
                if e[i] != 0 && shift >= 13 {
                    ev.vanish += 1;
                }
                if e[i] != 0 && (1..13).contains(&shift) {
                    let p = tensix_align_row(ca[i], cb[i], 0).0.unsigned_abs();
                    if p % (1 << shift) == 1 << (shift - 1) {
                        ev.product_tie += 1;
                    }
                }
                if let Some((x, d)) = ov.a_delta
                    && x == i
                {
                    al += d as i64;
                }
                sums[l] += al as i128;
                v.aligned_products[i] = fi(al as i128);
                v.product_exponents[i] = fi(e_col[i]);
                v.product_binades[i] = fi(bin_col[i]);
            }
            if top != 0 && sums[l] == 0 {
                ev.cancelled_live_lane += 1;
            }
            v.lanes[l].anchor = fi(anchor[l]);
            v.lanes[l].live = F::from_bool(live[l]);
            let f = |jj: usize| fi(anchor[l]) - fi(e_col[8 * l + jj]);
            let mut link = f(0) * f(1) * f(2);
            v.lanes[l].attainment[0] = link;
            for n in 1..NUM_LANE_ATT_LINKS {
                link *= f(2 * n + 1) * f(2 * n + 2);
                v.lanes[l].attainment[n] = link;
            }
            if let Some((ll, n)) = ov.att_delta
                && ll == l
            {
                v.lanes[l].attainment[n] += F::ONE;
            }
        }
        let acc_in = (
            acc.0 + ov.acc_in_delta[0],
            acc.1 + ov.acc_in_delta[1],
            acc.2 + ov.acc_in_delta[2],
        );
        v.acc_in_sign = fi(acc_in.0);
        v.acc_in_exponent = fi(acc_in.1);
        v.acc_in_significand = fi(acc_in.2);
        let mut cur = acc_in;
        let mut step_out = [(0i128, true); 2];
        for s in 0..2 {
            ev.steps += 1;
            let (ds, de, d) = cur;
            let xl = [
                anchor[2 * s] + 108 * live[2 * s] as i128,
                anchor[2 * s + 1] + 108 * live[2 * s + 1] as i128,
            ];
            let x_honest = xl[0].max(xl[1]).max(de);
            if x_honest == de && de > xl[0].max(xl[1]) {
                ev.x_from_acc += 1;
            } else if x_honest != 0 {
                ev.x_from_lane += 1;
            }
            let x = ov.x_set[s].unwrap_or(match ov.x_pick[s] {
                Some(0) => xl[0],
                Some(1) => xl[1],
                Some(2) => de,
                _ => x_honest,
            }) + ov.x_delta[s];
            let ta = term(sums[2 * s] << 13, x - xl[0], &ov.terms[2 * s]);
            let tb = term(sums[2 * s + 1] << 13, x - xl[1], &ov.terms[2 * s + 1]);
            let tw = term(d, x - de, &ov.terms[4 + s]);
            ev.lane_tie += ta.tie as u64 + tb.tie as u64;
            ev.acc_tie += tw.tie as u64;
            ev.inexact_term += ta.inexact as u64 + tb.inexact as u64 + tw.inexact as u64;
            fill_term_cols(&mut v.lane_terms[2 * s], &ta, &ov.terms[2 * s]);
            fill_term_cols(&mut v.lane_terms[2 * s + 1], &tb, &ov.terms[2 * s + 1]);
            let st = &mut v.steps[s];
            fill_term_cols(&mut st.acc_term, &tw, &ov.terms[4 + s]);
            st.common_exponent = fi(x);
            let vsum = ta.y + tb.y + (1 - 2 * ds) * tw.y;
            let z = ov.z[s].unwrap_or(vsum == 0) ^ ov.z_flip[s];
            let sign = ov.sign[s].unwrap_or(vsum < 0) ^ ov.sign_flip[s];
            let sum_abs = if ov.z_abs_zero[s] {
                F::ZERO
            } else {
                fi((1 - 2 * sign as i128) * vsum)
            };
            st.sum_sign = F::from_bool(sign);
            st.sum_abs = sum_abs;
            st.sum_is_zero = F::from_bool(z);
            let out;
            if z {
                if vsum == 0 && (sums[2 * s] != 0 || sums[2 * s + 1] != 0 || d != 0) {
                    ev.cancelled_step += 1;
                }
                st.truncation_power = F::ONE;
                st.lifting_power = F::ONE;
                st.carry_slack_inverse = F::from_canonical_u64(1 << 24).inverse();
                out = (ov.out_sign_flip[s] as i128, ov.out_exp_delta[s], ov.out_sig_delta[s]);
            } else {
                let width = ov.width_set[s].unwrap_or(bitlen(vsum.abs())) + ov.width_delta[s];
                let (trunc, lift): (i128, i128) = if (1..=32).contains(&width) {
                    (1 << (width - 24).max(0), 1 << (24 - width).max(0))
                } else {
                    (1, 1)
                };
                let lifted = fu(sum_abs * fi(lift)) as i128;
                let q = lifted / trunc + ov.q_delta[s];
                let rem = lifted - q * trunc;
                let tie = trunc >= 2 && 2 * rem == trunc;
                ev.final_tie += tie as u64;
                let mut ru = ov.ru[s].unwrap_or(2 * rem >= trunc);
                if ov.ru_tie_down[s] && tie {
                    ru = false;
                }
                if ov.ru_even[s] && tie {
                    ru = q & 1 == 1;
                }
                ru ^= ov.ru_flip[s];
                let rui = ru as i128;
                let slack = (2 * rui - 1) * (2 * rem - trunc) + rui - 1;
                let c = ov.c[s].unwrap_or(q + rui == 1 << 24) ^ ov.c_flip[s];
                ev.carry += (q + rui == 1 << 24) as u64;
                let ci = c as i128;
                st.sum_width = fi(width);
                st.truncation_power = fi(trunc);
                st.lifting_power = fi(lift);
                let (qlo, qhi) = split16(q);
                st.normalized_lo = qlo;
                st.normalized_hi = qhi;
                st.normalized_remainder = fi(rem);
                st.round_up = F::from_bool(ru);
                st.round_slack = fi(slack);
                st.round_carry = F::from_bool(c);
                st.carry_slack_inverse = fi((1 << 24) - q - rui).try_inverse().unwrap_or(F::ZERO);
                if c {
                    st.carry_slack_inverse = F::ZERO;
                }
                out = (
                    (sign ^ ov.out_sign_flip[s]) as i128,
                    x + width - 24 + ci + ov.out_exp_delta[s],
                    q + rui - ci * (1 << 23) + ov.out_sig_delta[s],
                );
                if sign {
                    ev.negative_out += 1;
                }
            }
            if ov.inv_garbage[s] {
                st.carry_slack_inverse += F::from_canonical_u64(12345);
            }
            st.out_sign = fi(out.0);
            st.out_exponent = fi(out.1);
            st.out_significand = fi(out.2);
            step_out[s] = (out.1, z);
            cur = out;
        }
        if honest.is_cell_final == F::ONE {
            let z1 = step_out[1].1;
            let word = cur.0 * (1i128 << 31) + cur.1 * (1 << 23) + cur.2 - (1 << 23) * (!z1) as i128 + ov.result_delta;
            let (lo, hi) = split16(word);
            v.cell_result_f32_lo = lo;
            v.cell_result_f32_hi = hi;
            acc = (0, 0, 0);
        } else {
            v.cell_result_f32_lo = fi(ov.result_delta);
            acc = cur;
        }
        census_in.push((anchor, binade, step_out));
        out_rows.push(row);
        if let Some(events) = events.as_deref_mut() {
            events.push(ev);
        }
    }
    // Census post-pass with the smallest admissible claims.
    let mut e_cell = 0i128;
    for (_, binades, steps) in &census_in {
        for &bn in binades.iter() {
            e_cell = e_cell.max(bn);
        }
        for &(exp, z) in steps {
            if !z {
                e_cell = e_cell.max(exp + 12);
            }
        }
    }
    let cell_zero = e_cell == 0;
    let e_cell = e_cell + cell_ov.e_cell_delta;
    let mut skips = 0i128;
    for (j, row) in out_rows.iter_mut().enumerate() {
        let ov = if cell_ov.row == j { cell_ov } else { &none };
        let anchor = census_in[j].0;
        let v: &mut View = row.borrow_mut();
        let e_row = e_cell + ov.e_cell_row_delta;
        v.e_cell = fi(e_row);
        let nz = ov.nz_set.unwrap_or(!cell_zero);
        v.cell_nonzero = F::from_bool(nz);
        for l in 0..4 {
            let g = if cell_zero {
                0
            } else if anchor[l] == 0 {
                e_row
            } else {
                (anchor[l] + 128).max(e_row)
            } + ov.grid_delta[l];
            v.lanes[l].grid = fi(g);
            for i in 8 * l..8 * l + 8 {
                let lam = fu(v.lambda_a[i]) as i128 + fu(v.lambda_b[i]) as i128;
                let mut skip = nz && g != 0 && lam < 128 * g + 45952;
                if ov.skip_clear == Some(i) || ov.skip_clear_all {
                    skip = false;
                }
                v.skip_flag[i] = F::from_bool(skip);
                skips += skip as i128;
            }
        }
        skips += ov.cell_skips_delta;
        v.cell_skips = fi(skips);
    }
    out_rows
}

/// The cell's exported FP32 word and skip count.
fn exports(rows: &[Row]) -> (u32, u64) {
    let last: &View = rows.last().unwrap().borrow();
    (
        (fu(last.cell_result_f32_lo) | (fu(last.cell_result_f32_hi) << 16)) as u32,
        fu(last.cell_skips),
    )
}

fn contexts() -> &'static [Ctx] {
    static CONTEXTS: OnceLock<Vec<Ctx>> = OnceLock::new();
    CONTEXTS.get_or_init(|| {
        let mut v = Vec::new();
        let mut seed = 1000u64;
        let mut add = |name: &str, h, w, k, fa, fb, lm| {
            seed += 77;
            v.push(Ctx::new(name, h, w, k, fa, fb, seed, lm));
        };
        add("uniform k64", 8, 8, 64, 0, 0, 0);
        add("uniform k128 padded", 5, 7, 128, 0, 0, 1);
        add("realistic k128", 4, 8, 128, 1, 1, 2);
        add("sparse k64 padded", 5, 5, 64, 2, 2, 0);
        add("large-then-small k128", 8, 4, 128, 3, 3, 0);
        add("small-then-large k128", 4, 8, 128, 4, 4, 2);
        add("very sparse k64", 8, 8, 64, 5, 5, 0);
        add("pow2 ties k64", 8, 8, 64, 6, 6, 0);
        add("pow2 ties k256 padded", 3, 5, 256, 6, 6, 2);
        add("cancel k64", 8, 8, 64, 7, 7, 0);
        add("cancel k128", 4, 8, 128, 7, 7, 1);
        add("lane scales k64", 8, 8, 64, 8, 8, 0);
        add("lane scales x uniform k128", 4, 4, 128, 8, 0, 2);
        add("zero rows k32", 9, 7, 32, 9, 0, 0);
        add("large-then-small x pow2 k256", 4, 4, 256, 3, 6, 0);
        add("realistic k1024", 2, 2, 1024, 1, 1, 2);
        add("uniform k32", 16, 8, 32, 0, 0, 1);
        add("pow2 x small-then-large k128", 4, 8, 128, 6, 4, 0);
        add("step cancel k64", 8, 8, 64, 10, 10, 0);
        add("step cancel k128", 8, 4, 128, 10, 10, 2);
        add("carry k32", 16, 8, 32, 11, 11, 0);
        add("carry k64 padded", 7, 7, 64, 11, 11, 2);
        add("carry k128", 8, 4, 128, 11, 11, 1);
        v
    })
}

/// `(ctx, cell, row)` of every live row with a tie, a carry or a cancellation, plus every
/// `stride`-th other row.
fn selected_rows(stride: usize) -> Vec<(usize, usize, usize)> {
    let mut out = Vec::new();
    let mut other = 0usize;
    for (ci, ctx) in contexts().iter().enumerate() {
        for (i, ev) in ctx.row_events.iter().enumerate() {
            let keep = ev.special() || {
                other += 1;
                other.is_multiple_of(stride)
            };
            if keep {
                out.push((ci, i / ctx.rpc(), i % ctx.rpc()));
            }
        }
    }
    out
}

fn col_names() -> Vec<String> {
    let m = &MATMUL_TENSIX_COL_MAP;
    let mut n = vec![String::new(); NUM_MATMUL_TENSIX_COLUMNS];
    for (c, s) in [
        (m.is_cell_final, "is_cell_final"),
        (m.is_padding, "is_padding"),
        (m.cell_step, "cell_step"),
        (m.cell_step_inv, "cell_step_inv"),
        (m.out_row, "out_row"),
        (m.out_col, "out_col"),
        (m.padding_onset_inv, "padding_onset_inv"),
        (m.operand_index_base_a, "operand_index_base_a"),
        (m.operand_index_base_b, "operand_index_base_b"),
        (m.col_carry, "col_carry"),
        (m.col_carry_inv, "col_carry_inv"),
        (m.acc_in_sign, "acc_in_sign"),
        (m.acc_in_exponent, "acc_in_exponent"),
        (m.acc_in_significand, "acc_in_significand"),
        (m.cell_result_f32_lo, "cell_result_f32_lo"),
        (m.cell_result_f32_hi, "cell_result_f32_hi"),
        (m.e_cell, "e_cell"),
        (m.cell_nonzero, "cell_nonzero"),
        (m.cell_skips, "cell_skips"),
    ] {
        n[c] = s.to_owned();
    }
    for i in 0..32 {
        n[m.operand_codes_a[i]] = "operand_codes_a".into();
        n[m.operand_codes_b[i]] = "operand_codes_b".into();
        n[m.aligned_products[i]] = "aligned_products".into();
        n[m.product_exponents[i]] = "product_exponents".into();
        n[m.product_binades[i]] = "product_binades".into();
        n[m.lambda_a[i]] = "lambda_a".into();
        n[m.lambda_b[i]] = "lambda_b".into();
        n[m.skip_flag[i]] = "skip_flag".into();
    }
    let term = |n: &mut Vec<String>, t: &TermView<usize>, p: &str| {
        for (c, s) in [
            (t.shift_power, "shift_power"),
            (t.value_lo, "value_lo"),
            (t.value_hi, "value_hi"),
            (t.remainder_lo, "remainder_lo"),
            (t.remainder_hi, "remainder_hi"),
            (t.remainder_bound_lo, "remainder_bound_lo"),
            (t.remainder_bound_hi, "remainder_bound_hi"),
        ] {
            n[c] = format!("{p}.{s}");
        }
    };
    for l in 0..4 {
        n[m.lanes[l].anchor] = "lane.anchor".into();
        n[m.lanes[l].live] = "lane.live".into();
        n[m.lanes[l].grid] = "lane.grid".into();
        for a in 0..3 {
            n[m.lanes[l].attainment[a]] = "lane.attainment".into();
        }
        term(&mut n, &m.lane_terms[l], "lane_term");
    }
    for st in &m.steps {
        term(&mut n, &st.acc_term, "acc_term");
        for (c, name) in [
            (st.common_exponent, "common_exponent"),
            (st.sum_sign, "sum_sign"),
            (st.sum_abs, "sum_abs"),
            (st.sum_is_zero, "sum_is_zero"),
            (st.sum_width, "sum_width"),
            (st.truncation_power, "truncation_power"),
            (st.lifting_power, "lifting_power"),
            (st.normalized_lo, "normalized_lo"),
            (st.normalized_hi, "normalized_hi"),
            (st.normalized_remainder, "normalized_remainder"),
            (st.round_up, "round_up"),
            (st.round_slack, "round_slack"),
            (st.round_carry, "round_carry"),
            (st.carry_slack_inverse, "carry_slack_inverse"),
            (st.out_sign, "out_sign"),
            (st.out_exponent, "out_exponent"),
            (st.out_significand, "out_significand"),
        ] {
            n[c] = format!("step.{name}");
        }
    }
    assert!(n.iter().all(|s| !s.is_empty()));
    n
}

/// Why a column of an accepted dishonest row may differ from the honest row without changing
/// any exported value, or `None` if it may not. These are the review's free columns.
fn benign_difference(c: usize, dishonest: &Row, honest: &Row) -> Option<&'static str> {
    let m = &MATMUL_TENSIX_COL_MAP;
    let h: &View = honest.borrow();
    let raised = fu(dishonest[c]) > fu(honest[c]);
    let same_integer = |lo: usize, hi: usize| {
        dishonest[lo] + F::from_canonical_u64(1 << 16) * dishonest[hi] == honest[lo] + F::from_canonical_u64(1 << 16) * honest[hi]
    };
    let mut terms: Vec<&TermView<usize>> = m.lane_terms.iter().collect();
    terms.extend(m.steps.iter().map(|s| &s.acc_term));
    for t in terms {
        for (lo, hi) in [
            (t.value_lo, t.value_hi),
            (t.remainder_lo, t.remainder_hi),
            (t.remainder_bound_lo, t.remainder_bound_hi),
        ] {
            if (c == lo || c == hi) && same_integer(lo, hi) {
                return Some("limb alias of the same integer");
            }
        }
    }
    if (c == m.cell_result_f32_lo || c == m.cell_result_f32_hi) && h.is_cell_final == F::ZERO {
        return Some("cell word on a non-final row");
    }
    for (st, hs) in m.steps.iter().zip(&h.steps) {
        let zero_step_free = [
            st.sum_width,
            st.truncation_power,
            st.lifting_power,
            st.normalized_lo,
            st.normalized_hi,
            st.normalized_remainder,
            st.round_slack,
            st.carry_slack_inverse,
        ];
        if hs.sum_is_zero == F::ONE && zero_step_free.contains(&c) {
            return Some("normalisation of a zero step");
        }
        if hs.round_carry == F::ONE && c == st.carry_slack_inverse {
            return Some("carry inverse of a carry step");
        }
    }
    let census_up = [m.e_cell, m.cell_nonzero, m.cell_skips];
    if raised && (census_up.contains(&c) || m.lanes.iter().any(|l| l.grid == c) || m.skip_flag.contains(&c)) {
        return Some("census raised");
    }
    if [m.cell_step_inv, m.col_carry_inv, m.padding_onset_inv].contains(&c) {
        return Some("schedule inverse with its gate off");
    }
    let operand = m.operand_codes_a.contains(&c) || m.operand_codes_b.contains(&c);
    if h.is_padding == F::ONE && (operand || m.lambda_a.contains(&c) || m.lambda_b.contains(&c)) {
        return Some("operand on a padding row");
    }
    None
}

/// Panics if an accepted dishonest cell differs from the honest one outside the free columns.
fn assert_benign(ctx: &Ctx, cell: usize, rows: &[Row], what: &str) {
    for (j, (r, h)) in rows.iter().zip(ctx.honest_rows(cell)).enumerate() {
        for c in 0..NUM_MATMUL_TENSIX_COLUMNS {
            if r[c] != h[c] && benign_difference(c, r, h).is_none() {
                panic!(
                    "{what}: ctx '{}' cell {cell} row {j} accepted with column {c} ({}) = {} instead of {}",
                    ctx.name,
                    col_names()[c],
                    r[c],
                    h[c]
                );
            }
        }
    }
}

/// Outcome tally of a set of dishonest witnesses.
#[derive(Default, Clone, Copy, Debug)]
struct Tally {
    tried: u64,
    noop: u64,
    rejected: u64,
    accepted: u64,
}

/// Re-witnesses `cell` with `ov`, checks it and records the outcome. A witness that is accepted
/// must differ only in free columns, export the honest word and claim no fewer skips.
fn attempt(ctx: &Ctx, cell: usize, ov: &Ov, tally: &mut Tally, what: &str) -> Result<(), Reject> {
    let rows = witness_cell(ctx, cell, Some(ov), None);
    tally.tried += 1;
    if rows == ctx.honest_rows(cell) {
        tally.noop += 1;
        return Ok(());
    }
    let verdict = ctx.check_cell(cell, ov.row, &rows);
    if verdict.is_err() {
        tally.rejected += 1;
        return verdict;
    }
    tally.accepted += 1;
    let (word, skips) = exports(&rows);
    let (honest_word, honest_skips) = exports(ctx.honest_rows(cell));
    assert!(
        word == honest_word && skips >= honest_skips,
        "{what}: ctx '{}' cell {cell} row {}: accepted export {word:08x}/{skips} vs honest {honest_word:08x}/{honest_skips}; {ov:?}",
        ctx.name,
        ov.row
    );
    assert_benign(ctx, cell, &rows, what);
    Ok(())
}

fn print_tallies(tag: &str, stats: &BTreeMap<String, Tally>) {
    println!(
        "{tag} {:<56} {:>8} {:>8} {:>9} {:>9}",
        "alternative", "tried", "no-op", "rejected", "accepted"
    );
    for (k, t) in stats {
        println!(
            "{tag} {k:<56} {:>8} {:>8} {:>9} {:>9}",
            t.tried, t.noop, t.rejected, t.accepted
        );
    }
}

// ==================================================================================================
// r1: the committed tables and the native model against the independent transcription
// ==================================================================================================

fn r1(steps: usize) {
    let align = committed(LutTable::TensixAlign);
    let mut rows = 0u64;
    for a in 0..=255u8 {
        for b in 0..=255u8 {
            let rejected = a & 0x7F == 0x7F || b & 0x7F == 0x7F;
            for s in 0..36u64 {
                let key = a as u64 + ((b as u64) << 8) + (s << 16);
                let got = align.get(&[key]).unwrap_or_else(|| panic!("TensixAlign has no row {key:#x}"));
                if rejected {
                    // Served only with an anchor beyond the 16-bit range check of `anchor - live`.
                    assert_eq!(
                        got,
                        [0, TENSIX_REJECT_EXPONENT, a as u64, b as u64, 0],
                        "rejected {a:#x} {b:#x}"
                    );
                    assert!(TENSIX_REJECT_EXPONENT + s > 1 << 16);
                    continue;
                }
                let want = match (spec::decode(a), spec::decode(b)) {
                    (Some(x), Some(y)) => {
                        let p = 16 * x.1 * y.1;
                        let mag = if s == 0 { p } else { (p + (1i128 << (s - 1))) >> s };
                        let t = x.2 + y.2;
                        [
                            fu(fi(if x.0 != y.0 { -mag } else { mag })),
                            (t + 19) as u64,
                            a as u64,
                            b as u64,
                            (spec::floor_log2(x.1 * y.1) + t - 6 + 139) as u64,
                        ]
                    }
                    _ => [0, 0, a as u64, b as u64, 0],
                };
                assert_eq!(got, want, "TensixAlign {a:#x} {b:#x} slot {s}");
                rows += 1;
            }
        }
    }
    assert_eq!(rows, 254 * 254 * 36);
    // No slot beyond 35: a negative or oversized lane shift has no row.
    for key in [36u64 << 16, fu(-F::ONE), fu(-F::from_canonical_u64(1 << 16))] {
        assert!(align.get(&[key]).is_none(), "{key:#x}");
    }
    let shift = committed(LutTable::TensixShift);
    for d in 0..256u64 {
        assert_eq!(shift.get(&[d]), Some(&[1u64 << d.min(29)][..]), "TensixShift {d}");
    }
    assert!(shift.get(&[256]).is_none() && shift.get(&[fu(-F::ONE)]).is_none());
    println!("R1 committed TensixAlign rows equal to the transcription: {rows}; rejected-code rows unbindable");

    let mut rng = Rng(42);
    let mut checked = 0;
    for it in 0..steps {
        let fam = it % 9;
        let a = family_row(fam, 16, 0, &mut rng);
        let b = family_row(if it % 5 == 0 { 0 } else { fam }, 16, 1, &mut rng);
        let r = rng.next();
        let acc = match r % 4 {
            0 => 0,
            1 => ((r >> 8) as u32 & 0x807F_FFFF) | ((100 + ((r >> 40) % 60) as u32) << 23),
            2 => (r >> 8) as u32 & 0x7FFF_FFFF | (((r >> 50) & 1) as u32) << 31,
            _ => ((r >> 8) as u32 & 0x807F_FFFF) | ((1 + ((r >> 40) % 254) as u32) << 23),
        };
        // Exponent field 255 is outside the model's domain.
        if (acc >> 23) & 0xFF == 255 {
            continue;
        }
        assert_eq!(
            step_bits(acc, &a, &b),
            spec::step(acc, &a, &b),
            "step acc={acc:08x} a={a:02x?} b={b:02x?}"
        );
        checked += 1;
    }
    assert!(checked * 10 >= steps * 9);
    println!("R1 step_bits == transcription on {checked} random steps");

    if let Ok(path) = std::env::var("TENSIX_MODEL_VECTORS") {
        let text = std::fs::read_to_string(path).unwrap();
        let hex = |s: &str| -> Vec<u8> {
            (0..s.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
                .collect()
        };
        let (mut steps, mut cells) = (0, 0);
        for line in text.lines() {
            let f: Vec<&str> = line.split(' ').collect();
            match f[0] {
                "step" => {
                    let acc = u32::from_str_radix(f[2], 16).unwrap();
                    assert_eq!(
                        spec::step(acc, &hex(f[3]), &hex(f[4])),
                        u32::from_str_radix(f[5], 16).unwrap(),
                        "{}",
                        f[1]
                    );
                    steps += 1;
                }
                "cell" => {
                    assert_eq!(
                        spec::cell(&hex(f[3]), &hex(f[4])).0,
                        u32::from_str_radix(f[5], 16).unwrap(),
                        "{}",
                        f[1]
                    );
                    cells += 1;
                }
                _ => {}
            }
        }
        assert!(steps > 0 && cells > 0);
        println!("R1 transcription reproduces the model vectors: {steps} steps, {cells} cells");
    }
}

#[test]
fn r1_committed_tables_and_native_model_match_transcription() {
    r1(50_000);
}

#[test]
#[ignore = "heavy: 2,000,000 random steps"]
fn r1_committed_tables_and_native_model_match_transcription_full() {
    r1(2_000_000);
}

// ==================================================================================================
// r2: honest traces: checker sanity, generator equivalence, spec results and census, coverage
// ==================================================================================================
#[test]
fn r2_honest_traces_and_generator_equivalence() {
    let mut total = Events::default();
    let names = col_names();
    for ctx in contexts() {
        let n = ctx.rows.len();
        for i in 0..n {
            assert!(
                !ctx.frame_bad(i, &ctx.rows[i], &ctx.rows[(i + 1) % n]),
                "{} row {i} constraints",
                ctx.name
            );
            assert_eq!(ctx.lookup_bad(&ctx.rows[i]), None, "{} row {i} lookups", ctx.name);
            assert!(!ctx.operand_bad(&ctx.rows[i]), "{} row {i} operands", ctx.name);
        }
        let rpc = ctx.rpc();
        for cell in 0..ctx.cells() {
            let rows = witness_cell(ctx, cell, None, None);
            for (j, (r, h)) in rows.iter().zip(ctx.honest_rows(cell)).enumerate() {
                if let Some(c) = (0..NUM_MATMUL_TENSIX_COLUMNS).find(|&c| r[c] != h[c]) {
                    panic!("{}: generator differs at cell {cell} row {j} col {c} {}", ctx.name, names[c]);
                }
            }
            let (a, b, la, lb) = ctx.cell_operands(cell);
            let (word, count) = exports(&rows);
            assert_eq!(word, spec::cell(a, b).0, "{} cell {cell} result vs spec", ctx.name);
            let (grids, want) = spec::census(a, b, la, lb);
            assert_eq!(count, want, "{} cell {cell} census vs spec", ctx.name);
            for (j, r) in rows.iter().enumerate() {
                let v: &View = r.borrow();
                for l in 0..4 {
                    assert_eq!(fu(v.lanes[l].grid), grids[4 * j + l], "{} cell {cell} grid", ctx.name);
                }
            }
            assert!(rpc * ctx.cells() == ctx.row_events.len());
        }
        ctx.row_events.iter().for_each(|e| total.add(e));
    }
    println!("R2 events over {} honest traces: {total:?}", contexts().len());
    // The traces must keep exercising every rounding and cancellation path the attacks target.
    for (what, got, min) in [
        ("lane-term ties", total.lane_tie, 100),
        ("accumulator-term ties", total.acc_tie, 15),
        ("final ties", total.final_tie, 100),
        ("carries", total.carry, 50),
        ("cancelled steps", total.cancelled_step, 100),
        ("cancelled live lanes", total.cancelled_live_lane, 100),
        ("empty lanes", total.empty_lane, 500),
        ("negative outputs", total.negative_out, 1000),
        ("X from the accumulator", total.x_from_acc, 1000),
    ] {
        assert!(got >= min, "honest traces have only {got} {what} (want >= {min})");
    }
}

// ==================================================================================================
// r3: single-column mutation sweep on honest rows
// ==================================================================================================
fn r3(stride: usize) {
    let names = col_names();
    let mut accepted: BTreeMap<(String, &'static str), u64> = BTreeMap::new();
    let (mut tried, mut rejected, mut rows_used) = (0u64, 0u64, 0u64);
    for ctx in contexts() {
        for i in (0..ctx.rows.len()).step_by(stride) {
            let honest = ctx.rows[i];
            rows_used += 1;
            for c in 0..NUM_MATMUL_TENSIX_COLUMNS {
                let orig = honest[c];
                for val in [
                    orig + F::ONE,
                    orig - F::ONE,
                    orig + F::from_canonical_u64(1 << 16),
                    F::ZERO,
                    F::ONE,
                    orig + fi((PRIME - 1) / 2),
                    orig + F::from_canonical_u64(1 << 32),
                    orig - F::from_canonical_u64(1 << 13),
                ] {
                    if val == orig {
                        continue;
                    }
                    let mut row = honest;
                    row[c] = val;
                    tried += 1;
                    if ctx.check_row(i, &row).is_err() {
                        rejected += 1;
                        continue;
                    }
                    let why = benign_difference(c, &row, &honest).unwrap_or_else(|| {
                        panic!(
                            "ctx '{}' row {i}: column {c} ({}) = {val} accepted instead of {orig}",
                            ctx.name, names[c]
                        )
                    });
                    *accepted.entry((names[c].clone(), why)).or_default() += 1;
                }
            }
        }
    }
    println!("R3 single-column mutations tried {tried} on {rows_used} rows, rejected {rejected}; accepted (free columns):");
    for ((name, why), count) in &accepted {
        println!("R3   {name:<32} {why:<40} {count}");
    }
    assert!(rejected > tried * 9 / 10);
}

#[test]
fn r3_single_column_sweep() {
    r3(151);
}

#[test]
#[ignore = "heavy: about 1.6 million mutations"]
fn r3_single_column_sweep_full() {
    r3(7);
}

// ==================================================================================================
// r4: cheat + repair search
// ==================================================================================================
const KIND_NAMES: [&str; 50] = [
    "anchor +-d",
    "anchor = second largest",
    "live flip",
    "aligned product +-1",
    "product exponent +-1",
    "product binade +-1",
    "X +-d",
    "X = other candidate",
    "shift power x2 or /2",
    "term value +-1 (remainder repaired)",
    "term: other choice at exact tie",
    "term: other rounding mode",
    "sum sign flip",
    "zero flag flip",
    "width +-1 (q, rem repaired)",
    "q +-1 (rem repaired)",
    "round_up flip",
    "final tie rounded down",
    "final tie to even",
    "carry flip",
    "out exponent +-1",
    "out significand +-1",
    "out sign flip",
    "acc_in +-1",
    "cell result +-d",
    "E_CELL -1 (whole cell)",
    "E_CELL -1 (one row)",
    "cell_nonzero = 0",
    "lane grid -d",
    "skip flag cleared",
    "all skip flags of row cleared",
    "cell_skips -1",
    "swap products across lanes (codes+lambda)",
    "swap products across lanes (codes only)",
    "attainment link +1",
    "value_hi alias, lo compensated",
    "value_hi alias, uncompensated",
    "remainder_hi alias",
    "carry inverse garbage",
    "zero flag set with sum_abs forced 0",
    "combo: X +d and width -d",
    "combo: anchor +d and X_L-compensating X",
    "combo: Y_a +d and Y_b -d",
    "combo: lane Y +d and acc W -+d",
    "combo: width +-1 and carry flip",
    "combo: sum sign flip and out sign flip",
    "combo: q +-1 and round_up flip",
    "combo: E_CELL -1 and all grids -1",
    "combo: live flip and X -+108",
    "combo: live lane declared empty",
];
const NUM_KINDS: usize = KIND_NAMES.len();

fn apply_kind(kind: usize, ov: &mut Ov, rng: &mut Rng) {
    let l = rng.below(4) as usize;
    let s = rng.below(2) as usize;
    let t = if rng.coin() { 2 * s + rng.below(2) as usize } else { 4 + s };
    let i = rng.below(32) as usize;
    let pm = |rng: &mut Rng| if rng.coin() { 1 } else { -1 };
    match kind {
        0 => ov.anchor_delta[l] = pm(rng) * (1 + rng.below(3) as i128),
        1 => ov.anchor_second[l] = true,
        2 => ov.live_flip[l] = true,
        3 => ov.a_delta = Some((i, pm(rng))),
        4 => ov.e_delta = Some((i, pm(rng))),
        5 => ov.binade_delta = Some((i, pm(rng))),
        6 => ov.x_delta[s] = pm(rng) * (1 + rng.below(3) as i128),
        7 => ov.x_pick[s] = Some(rng.below(3) as u8),
        8 => ov.terms[t].p_mode = 1 + rng.below(2) as u8,
        9 => ov.terms[t].y_delta = pm(rng),
        10 => ov.terms[t].y_mode = 1,
        11 => ov.terms[t].y_mode = 2 + rng.below(5) as u8,
        12 => ov.sign_flip[s] = true,
        13 => ov.z_flip[s] = true,
        14 => ov.width_delta[s] = pm(rng),
        15 => ov.q_delta[s] = pm(rng),
        16 => ov.ru_flip[s] = true,
        17 => ov.ru_tie_down[s] = true,
        18 => ov.ru_even[s] = true,
        19 => ov.c_flip[s] = true,
        20 => ov.out_exp_delta[s] = pm(rng),
        21 => ov.out_sig_delta[s] = pm(rng),
        22 => ov.out_sign_flip[s] = true,
        23 => ov.acc_in_delta[rng.below(3) as usize] = pm(rng),
        24 => ov.result_delta = pm(rng) * (1i128 << rng.below(32)),
        25 => ov.e_cell_delta = -1 - rng.below(2) as i128,
        26 => ov.e_cell_row_delta = -1,
        27 => ov.nz_set = Some(false),
        28 => ov.grid_delta[l] = -1 - rng.below(3) as i128,
        29 => ov.skip_clear = Some(i),
        30 => ov.skip_clear_all = true,
        31 => ov.cell_skips_delta = -1,
        32 | 33 => {
            let j = (i + 8 + 8 * rng.below(3) as usize) % 32;
            ov.swap = Some((i, j, kind == 32));
        }
        34 => ov.att_delta = Some((l, rng.below(3) as usize)),
        35 => {
            ov.terms[t].alias_hi = pm(rng) * (1 + rng.below(3) as i128);
            ov.terms[t].alias_comp = true;
        }
        36 => ov.terms[t].alias_hi = pm(rng) * (1 + rng.below(3) as i128),
        37 => ov.terms[t].r_alias = pm(rng),
        38 => ov.inv_garbage[s] = true,
        39 => {
            ov.z[s] = Some(true);
            ov.z_abs_zero[s] = true;
        }
        40 => {
            let d = pm(rng) * (1 + rng.below(2) as i128);
            ov.x_delta[s] = d;
            ov.width_delta[s] = -d;
        }
        41 => {
            let d = pm(rng);
            ov.anchor_delta[2 * s] = d;
            ov.anchor_delta[2 * s + 1] = d;
        }
        42 => {
            let d = pm(rng);
            ov.terms[2 * s].y_delta = d;
            ov.terms[2 * s + 1].y_delta = -d;
        }
        43 => {
            let d = pm(rng);
            ov.terms[2 * s + rng.below(2) as usize].y_delta = d;
            ov.terms[4 + s].y_delta = if rng.coin() { d } else { -d };
        }
        44 => {
            ov.width_delta[s] = pm(rng);
            ov.c_flip[s] = true;
        }
        45 => {
            ov.sign_flip[s] = true;
            ov.out_sign_flip[s] = true;
        }
        46 => {
            ov.q_delta[s] = pm(rng);
            ov.ru_flip[s] = true;
        }
        47 => {
            ov.e_cell_delta = -1;
            ov.grid_delta = [-1; 4];
        }
        48 => {
            ov.live_flip[l] = true;
            ov.x_delta[l / 2] = pm(rng) * 108;
        }
        _ => {
            ov.anchor_set[l] = Some(0);
            ov.live_set[l] = Some(false);
        }
    }
}

/// Honest rows where `kind` is effective rather than a no-op, for the targeted half of a run.
fn kind_targets(kind: usize) -> Option<fn(&Events) -> bool> {
    match kind {
        10 => Some(|e| e.lane_tie + e.acc_tie > 0),
        8 | 11 => Some(|e| e.inexact_term > 0),
        17 | 18 => Some(|e| e.final_tie > 0),
        19 | 44 => Some(|e| e.carry > 0),
        13 | 39 => Some(|e| e.cancelled_step > 0),
        1 | 49 => Some(|e| e.cancelled_live_lane > 0),
        _ => None,
    }
}

/// `per_kind` single-cheat trials of every kind (half on rows where the kind is effective, when
/// such rows are known) and `multi` trials with two or three cheats.
fn r4_targeted(per_kind: usize, multi: usize) {
    let ctxs = contexts();
    let mut rng = Rng(20261208);
    let mut stats: BTreeMap<String, Tally> = BTreeMap::new();
    let mut by_kind = [Tally::default(); NUM_KINDS];
    let random_site = |rng: &mut Rng| {
        let ci = rng.below(ctxs.len() as u64) as usize;
        let cell = rng.below(ctxs[ci].cells() as u64) as usize;
        (ci, cell, rng.below(ctxs[ci].rpc() as u64) as usize)
    };
    for kind in 0..NUM_KINDS {
        let pool: Vec<(usize, usize, usize)> = match kind_targets(kind) {
            Some(pred) => ctxs
                .iter()
                .enumerate()
                .flat_map(|(ci, ctx)| {
                    let rpc = ctx.rpc();
                    ctx.row_events
                        .iter()
                        .enumerate()
                        .filter(|(_, e)| pred(e))
                        .map(move |(i, _)| (ci, i / rpc, i % rpc))
                })
                .collect(),
            None => Vec::new(),
        };
        for n in 0..per_kind {
            let (ci, cell, row) = if n % 2 == 0 && !pool.is_empty() {
                pool[rng.below(pool.len() as u64) as usize]
            } else {
                random_site(&mut rng)
            };
            let mut ov = Ov::at(row);
            apply_kind(kind, &mut ov, &mut rng);
            let _ = attempt(&ctxs[ci], cell, &ov, &mut by_kind[kind], KIND_NAMES[kind]);
        }
        stats.insert(format!("{kind:02} {}", KIND_NAMES[kind]), by_kind[kind]);
    }
    let mut multi_tally = Tally::default();
    for _ in 0..multi {
        let (ci, cell, row) = random_site(&mut rng);
        let mut ov = Ov::at(row);
        let count = 2 + rng.below(2);
        for _ in 0..count {
            apply_kind(rng.below(NUM_KINDS as u64) as usize, &mut ov, &mut rng);
        }
        let _ = attempt(&ctxs[ci], cell, &ov, &mut multi_tally, "multi-cheat");
    }
    stats.insert("multi-cheat (2 or 3 kinds)".into(), multi_tally);
    print_tallies("R4", &stats);
    for (kind, t) in by_kind.iter().enumerate() {
        assert!(
            t.tried as usize == per_kind && t.tried - t.noop >= 10,
            "{}: {t:?}",
            KIND_NAMES[kind]
        );
    }
}

#[test]
fn r4_cheat_and_repair_every_kind() {
    r4_targeted(1_000, 10_000);
}

/// The review's random search: 1 to 3 cheats per trial, uniformly random sites.
#[test]
#[ignore = "heavy: 3,000,000 random trials"]
fn r4_random_cheat_and_repair_search_full() {
    let ctxs = contexts();
    let trials = 3_000_000;
    let mut rng = Rng(20261208);
    let mut by_kind = [Tally::default(); NUM_KINDS];
    let mut multi_tally = Tally::default();
    for _ in 0..trials {
        let ci = rng.below(ctxs.len() as u64) as usize;
        let ctx = &ctxs[ci];
        let cell = rng.below(ctx.cells() as u64) as usize;
        let mut ov = Ov::at(rng.below(ctx.rpc() as u64) as usize);
        let count = match rng.below(10) {
            0..=5 => 1,
            6..=8 => 2,
            _ => 3,
        };
        let mut kinds = Vec::new();
        for _ in 0..count {
            let k = rng.below(NUM_KINDS as u64) as usize;
            apply_kind(k, &mut ov, &mut rng);
            kinds.push(k);
        }
        let tally = if count == 1 {
            &mut by_kind[kinds[0]]
        } else {
            &mut multi_tally
        };
        let _ = attempt(ctx, cell, &ov, tally, "random cheat");
    }
    let mut stats: BTreeMap<String, Tally> = (0..NUM_KINDS)
        .map(|k| (format!("{k:02} {}", KIND_NAMES[k]), by_kind[k]))
        .collect();
    stats.insert("multi-cheat (2 or 3 kinds)".into(), multi_tally);
    print_tallies("R4", &stats);
    println!("R4 trials {trials}");
}

// ==================================================================================================
// r5: exhaustive enumeration of the discrete prover decisions of a row
// ==================================================================================================
fn r5(units: &[(usize, usize, usize)]) {
    let ctxs = contexts();
    let (mut anchors, mut xs, mut decisions) = (Tally::default(), Tally::default(), Tally::default());
    let (mut lanes, mut steps, mut zero_accepts) = (0u64, 0u64, 0u64);
    for &(ci, cell, row) in units {
        let ctx = &ctxs[ci];
        let hv: View = *<Row as Borrow<View>>::borrow(&ctx.honest_rows(cell)[row]);
        // (a) anchor x live, per lane: anchor in [-2, 75]
        for l in 0..4 {
            let mut ok = 0;
            for anchor in -2..=75i128 {
                for live in [false, true] {
                    let mut ov = Ov::at(row);
                    ov.anchor_set[l] = Some(anchor);
                    ov.live_set[l] = Some(live);
                    if attempt(ctx, cell, &ov, &mut anchors, "anchor/live").is_ok() {
                        ok += 1;
                        assert_eq!(
                            (fi(anchor), F::from_bool(live)),
                            (hv.lanes[l].anchor, hv.lanes[l].live),
                            "anchor/live"
                        );
                    }
                }
            }
            assert_eq!(
                ok, 1,
                "ctx '{}' cell {cell} row {row} lane {l}: exactly the honest (anchor, live)",
                ctx.name
            );
            lanes += 1;
        }
        // (b) X per step: [-2, 420]
        for s in 0..2 {
            let mut ok = 0;
            for x in -2..=420i128 {
                let mut ov = Ov::at(row);
                ov.x_set[s] = Some(x);
                if attempt(ctx, cell, &ov, &mut xs, "common exponent").is_ok() {
                    ok += 1;
                    assert_eq!(fi(x), hv.steps[s].common_exponent, "X");
                }
            }
            assert_eq!(
                ok, 1,
                "ctx '{}' cell {cell} row {row} step {s}: exactly the honest X",
                ctx.name
            );
        }
        // (c) (sign, z, width, round_up, carry) per step
        for s in 0..2 {
            let hs = &hv.steps[s];
            let honest_zero = hs.sum_is_zero == F::ONE;
            for sign in [false, true] {
                for z in [false, true] {
                    for width in 0..=34i128 {
                        for ru in [false, true] {
                            for c in [false, true] {
                                let mut ov = Ov::at(row);
                                ov.sign[s] = Some(sign);
                                ov.z[s] = Some(z);
                                ov.width_set[s] = Some(width);
                                ov.ru[s] = Some(ru);
                                ov.c[s] = Some(c);
                                if attempt(ctx, cell, &ov, &mut decisions, "decision tuple").is_ok() {
                                    if honest_zero {
                                        zero_accepts += 1;
                                        assert!(z && !sign, "zero step accepted with z=0 or sign=1");
                                    } else {
                                        assert_eq!(
                                            (
                                                F::from_bool(sign),
                                                F::from_bool(z),
                                                fi(width),
                                                F::from_bool(ru),
                                                F::from_bool(c)
                                            ),
                                            (hs.sum_sign, hs.sum_is_zero, hs.sum_width, hs.round_up, hs.round_carry),
                                            "decision tuple not unique"
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
            steps += 1;
        }
    }
    println!(
        "R5 rows {}: lanes {lanes}, steps {steps}; anchor/live {anchors:?}; X {xs:?}; decision tuples {decisions:?} \
         (accepted on zero steps, where the tuple is a don't-care: {zero_accepts})",
        units.len()
    );
}

#[test]
fn r5_exhaustive_decision_enumeration() {
    // Rows of cells of one or two rows (cheap to re-witness): every other special row, and others.
    let units: Vec<_> = selected_rows(41)
        .into_iter()
        .filter(|&(ci, _, _)| contexts()[ci].rpc() <= 2)
        .step_by(2)
        .collect();
    let specials = units
        .iter()
        .filter(|&&(ci, cell, row)| contexts()[ci].row_events[cell * contexts()[ci].rpc() + row].special());
    assert!(units.len() >= 120 && specials.count() >= 60, "{}", units.len());
    r5(&units);
}

#[test]
#[ignore = "heavy: about 3.6 million candidates"]
fn r5_exhaustive_decision_enumeration_full() {
    let mut units = Vec::new();
    for (ci, ctx) in contexts().iter().enumerate() {
        let mut rng = Rng(900 + ci as u64);
        for _ in 0..60 {
            units.push((
                ci,
                rng.below(ctx.cells() as u64) as usize,
                rng.below(ctx.rpc() as u64) as usize,
            ));
        }
    }
    r5(&units);
}

// ==================================================================================================
// r6: term value uniqueness over the field
// ==================================================================================================

/// For `2x + P = 2P*Y + r'` with `r' in [0, 2P)` and `Y + 2^28 = lo + 2^13*m`, `lo, m < 2^16`:
/// only the Euclidean floor is admissible. Exhaustive in `r'` up to `P = 2^exhaustive_max`.
fn r6(exhaustive_max: u32, xs_small: usize, xs_large: usize, probes: usize) {
    let mut rng = Rng(7);
    let mut checked = 0u64;
    for n in 0..=29u32 {
        let p: i128 = 1 << n;
        let inv = fi(2 * p).inverse();
        let exhaustive = n <= exhaustive_max;
        for _ in 0..(if exhaustive { xs_small } else { xs_large }) {
            let x: i128 = match rng.below(3) {
                0 => (rng.below(57_600 + 1) as i128 - 28_800) << 13,
                1 => (1 << 23) + rng.below(1 << 23) as i128,
                _ => rng.below(1 << 28) as i128 - (1 << 27),
            };
            let honest = (2 * x + p).div_euclid(2 * p);
            let mut admissible = Vec::new();
            let mut probe = |r: i128| {
                let y = fu((fi(2 * x + p) - fi(r)) * inv) as i128;
                let y_signed = if y > PRIME / 2 { y - PRIME } else { y };
                if (0..(1i128 << 29) + (1 << 16)).contains(&(y_signed + (1 << 28))) {
                    admissible.push(y_signed);
                }
            };
            if exhaustive {
                for r in 0..2 * p {
                    probe(r);
                }
                checked += 2 * p as u64;
            } else {
                for _ in 0..probes {
                    probe(rng.below(2 * p as u64) as i128);
                }
                probe((2 * x + p).rem_euclid(2 * p));
                checked += probes as u64 + 1;
            }
            admissible.sort();
            admissible.dedup();
            assert_eq!(admissible, vec![honest], "term value not unique: x={x} P=2^{n}");
        }
    }
    println!("R6 remainder candidates probed: {checked}; the admissible Y was always the Euclidean floor");
}

#[test]
fn r6_term_value_uniqueness_over_the_field() {
    r6(12, 8, 6, 5_000);
}

#[test]
#[ignore = "heavy: about 21 million remainders"]
fn r6_term_value_uniqueness_over_the_field_full() {
    r6(12, 40, 6, 200_000);
}

// ==================================================================================================
// r7: every tie and every rounding decision of a row
// ==================================================================================================
fn r7(sites: &[(usize, usize, usize)]) -> BTreeMap<String, Tally> {
    let ctxs = contexts();
    let mut stats: BTreeMap<String, Tally> = BTreeMap::new();
    for &(ci, cell, row) in sites {
        let ctx = &ctxs[ci];
        let mut run = |name: &str, ov: &Ov| {
            let tally = stats.entry(name.to_owned()).or_default();
            let _ = attempt(ctx, cell, ov, tally, name);
        };
        for t in 0..6 {
            for mode in 1..=6u8 {
                let mut ov = Ov::at(row);
                ov.terms[t].y_mode = mode;
                let name = match (t < 4, mode) {
                    (true, 1) => "lane term: tie the other way (toward -inf)",
                    (true, 2) => "lane term: truncate toward zero",
                    (true, 3) => "lane term: half away from zero",
                    (true, 4) => "lane term: half toward -inf",
                    (true, 5) => "lane term: floor",
                    (true, _) => "lane term: ceil",
                    (false, 1) => "acc term: tie the other way (toward zero)",
                    (false, 2) => "acc term: truncate toward zero",
                    (false, 3) => "acc term: half away (= honest)",
                    (false, 4) => "acc term: half toward -inf on magnitude",
                    (false, 5) => "acc term: floor",
                    (false, _) => "acc term: ceil",
                };
                run(name, &ov);
            }
            for d in [-1i128, 1] {
                let mut ov = Ov::at(row);
                ov.terms[t].y_delta = d;
                run(
                    if t < 4 {
                        "lane term: value +-1"
                    } else {
                        "acc term: value +-1"
                    },
                    &ov,
                );
            }
        }
        for s in 0..2 {
            let mut ov = Ov::at(row);
            ov.ru_tie_down[s] = true;
            run("final: tie rounded toward zero", &ov);
            let mut ov = Ov::at(row);
            ov.ru_even[s] = true;
            run("final: tie to even", &ov);
            let mut ov = Ov::at(row);
            ov.ru_flip[s] = true;
            run("final: round_up flipped", &ov);
            let mut ov = Ov::at(row);
            ov.c_flip[s] = true;
            run("final: carry flipped", &ov);
            for d in [-1i128, 1] {
                let mut ov = Ov::at(row);
                ov.width_delta[s] = d;
                run("final: width +-1, q and remainder repaired", &ov);
                let mut ov = Ov::at(row);
                ov.width_delta[s] = d;
                ov.out_exp_delta[s] = -d;
                run("final: width +-1, out exponent kept", &ov);
                let mut ov = Ov::at(row);
                ov.q_delta[s] = d;
                run("final: q +-1, remainder repaired", &ov);
                let mut ov = Ov::at(row);
                ov.x_delta[s] = d;
                run("X +-1, everything downstream repaired", &ov);
            }
            for pick in 0..3u8 {
                let mut ov = Ov::at(row);
                ov.x_pick[s] = Some(pick);
                run("X = each of the three candidates", &ov);
            }
        }
        for i in 0..32 {
            for d in [-1i128, 1] {
                let mut ov = Ov::at(row);
                ov.a_delta = Some((i, d));
                run("product: aligned value +-1 (other rounding)", &ov);
            }
        }
        for l in 0..4 {
            for d in [-1i128, 1] {
                let mut ov = Ov::at(row);
                ov.anchor_delta[l] = d;
                run("lane anchor +-1, products re-aligned", &ov);
            }
            let mut ov = Ov::at(row);
            ov.anchor_second[l] = true;
            run("lane anchor = second largest exponent", &ov);
            let mut ov = Ov::at(row);
            ov.anchor_set[l] = Some(0);
            ov.live_set[l] = Some(false);
            run("live lane declared empty", &ov);
            let mut ov = Ov::at(row);
            ov.live_flip[l] = true;
            run("live flag flipped", &ov);
        }
    }
    print_tallies("R7", &stats);
    for (name, t) in &stats {
        assert_eq!(t.accepted, 0, "{name}: {t:?}");
    }
    stats
}

#[test]
fn r7_rounding_alternatives_on_special_rows() {
    let sites = selected_rows(53);
    assert!(sites.len() >= 300, "{}", sites.len());
    let stats = r7(&sites);
    let effective = |name: &str| stats[name].tried - stats[name].noop;
    // Every tie kind must be taken the other way on real ties, not only on no-op rows.
    for (name, min) in [
        ("lane term: tie the other way (toward -inf)", 100),
        ("acc term: tie the other way (toward zero)", 15),
        ("final: tie rounded toward zero", 100),
        ("final: tie to even", 25),
        ("final: carry flipped", 300),
    ] {
        assert!(effective(name) >= min, "{name}: only {} effective", effective(name));
    }
}

#[test]
#[ignore = "heavy: every live row, about 440,000 trials"]
fn r7_rounding_alternatives_on_every_row_full() {
    let sites = selected_rows(1);
    r7(&sites);
}

// ==================================================================================================
// r8: census cannot be understated
// ==================================================================================================
fn r8(cell_stride: usize) -> u64 {
    let ctxs = contexts();
    let mut stats: BTreeMap<String, Tally> = BTreeMap::new();
    let mut rows_covered = 0u64;
    for ctx in ctxs {
        for cell in (0..ctx.cells()).step_by(cell_stride) {
            let mut run = |name: &str, ov: &Ov| {
                let tally = stats.entry(name.to_owned()).or_default();
                let _ = attempt(ctx, cell, ov, tally, name);
            };
            for d in 1..=3i128 {
                let mut ov = Ov::at(0);
                ov.e_cell_delta = -d;
                run("E_CELL lowered over the whole cell, grids and skips repaired", &ov);
            }
            for row in 0..ctx.rpc() {
                rows_covered += 1;
                let hv: View = *<Row as Borrow<View>>::borrow(&ctx.honest_rows(cell)[row]);
                let mut ov = Ov::at(row);
                ov.e_cell_row_delta = -1;
                run("E_CELL lowered on one row", &ov);
                let mut ov = Ov::at(row);
                ov.nz_set = Some(false);
                run("cell_nonzero = 0 on one row, skips repaired", &ov);
                let mut ov = Ov::at(row);
                ov.skip_clear_all = true;
                run("all skip flags of a row cleared, count repaired", &ov);
                let mut ov = Ov::at(row);
                ov.cell_skips_delta = -1;
                run("cell_skips -1 from one row on", &ov);
                for l in 0..4 {
                    for d in 1..=2i128 {
                        let mut ov = Ov::at(row);
                        ov.grid_delta[l] = -d;
                        run("lane grid lowered, skips repaired", &ov);
                    }
                }
                for i in 0..32 {
                    if hv.skip_flag[i] == F::ONE {
                        let mut ov = Ov::at(row);
                        ov.skip_clear = Some(i);
                        run("one true skip flag cleared, count repaired", &ov);
                    }
                }
            }
        }
    }
    print_tallies("R8", &stats);
    for (name, t) in &stats {
        assert_eq!(t.accepted, 0, "{name}: {t:?}");
        assert!(t.tried > t.noop, "{name}: only no-ops");
    }
    rows_covered
}

#[test]
fn r8_census_cannot_be_understated() {
    let rows = r8(7);
    assert!(rows >= 300, "{rows}");
}

#[test]
#[ignore = "heavy: every cell, about 92,000 trials"]
fn r8_census_cannot_be_understated_full() {
    r8(1);
}

/// The coefficient of column `c` in the linear expression `column`.
fn unit_coefficient(column: &Column<F>, c: usize) -> F {
    let mut table: Vec<PolynomialValues<F>> = (0..NUM_MATMUL_TENSIX_COLUMNS)
        .map(|_| PolynomialValues::new(vec![F::ZERO]))
        .collect();
    let zero = column.eval_table(&table, 0, &[]);
    table[c].values[0] = F::ONE;
    column.eval_table(&table, 0, &[]) - zero
}

/// The index of the unique lookup into `table` that satisfies `pred`.
fn find_lookup(lookups: &[LutLookup<F>], table: LutTable, pred: impl Fn(&LutLookup<F>) -> bool) -> usize {
    let found: Vec<usize> = (0..lookups.len())
        .filter(|&n| lookups[n].table == table && pred(&lookups[n]))
        .collect();
    assert_eq!(found.len(), 1, "{table:?}");
    found[0]
}

// ==================================================================================================
// r9: operands the PIP rejects (0x7F / 0xFF) cannot be bound
// ==================================================================================================
#[test]
fn r9_rejected_codes_fail_a_lookup() {
    let (h, w, k) = (1usize, 1usize, 32usize);
    let program = S::new(h, w, k);
    let mut a = vec![0u8; k];
    let mut b = vec![0u8; k];
    (a[0], b[0], a[9], b[9]) = (0x7F, 0x38, 0xFF, 0x7F);
    let la = vec![30_000u64; k];
    let lb = vec![30_000u64; k];
    let (rows, pis) = program.generate_trace(&a, &b, &la, &lb);
    let ctx = Ctx {
        name: "rejected codes".into(),
        program,
        a,
        b,
        la,
        lb,
        rows,
        pis,
        lookups: matmul_tensix_lut_lookups::<F>(),
        row_events: Vec::new(),
    };
    // The filler's row: both products' TensixAlign lookups are unserved.
    let failures = ctx.lookup_failures(&ctx.rows[0], false);
    let failed_tables: Vec<LutTable> = failures.iter().map(|&n| ctx.lookups[n].table).collect();
    println!("R9 filler row: unserved lookups {failures:?} on {failed_tables:?}");
    assert!(
        failed_tables.iter().filter(|&&t| t == LutTable::TensixAlign).count() >= 2,
        "{failed_tables:?}"
    );

    // Every binding the committed rows allow: product exponent and values from the rejected row,
    // anchor = TENSIX_REJECT_EXPONENT + slot, either live flag. Each fails the anchor range check.
    let m = &MATMUL_TENSIX_COL_MAP;
    let mut bindings = 0;
    for (product, lane) in [(0usize, 0usize), (9, 1)] {
        let (_, exponent, _, _, _) = tensix_align_row(ctx.a[product], ctx.b[product], 0);
        let align_lookup = find_lookup(&ctx.lookups, LutTable::TensixAlign, |l| {
            unit_coefficient(&l.values[0], m.aligned_products[product]) == F::ONE
        });
        let range_lookup = find_lookup(&ctx.lookups, LutTable::Range16, |l| {
            unit_coefficient(&l.keys[0], m.lanes[lane].anchor) == F::ONE
                && unit_coefficient(&l.keys[0], m.lanes[lane].live) == -F::ONE
        });
        assert_eq!(exponent, TENSIX_REJECT_EXPONENT);
        for slot in 0..36u64 {
            for live in [F::ZERO, F::ONE] {
                let mut row = ctx.rows[0];
                row[m.product_exponents[product]] = F::from_canonical_u64(exponent);
                row[m.aligned_products[product]] = F::ZERO;
                row[m.product_binades[product]] = F::ZERO;
                row[m.lanes[lane].anchor] = F::from_canonical_u64(exponent + slot);
                row[m.lanes[lane].live] = live;
                let failures = ctx.lookup_failures(&row, false);
                let product_lookup = failures.contains(&align_lookup);
                assert!(
                    !product_lookup,
                    "product {product} slot {slot}: the rejected row should serve its own binding"
                );
                let anchor_range = failures.contains(&range_lookup);
                assert!(
                    anchor_range,
                    "product {product} slot {slot}: anchor - live passed its range check"
                );
                bindings += 1;
            }
        }
    }
    println!("R9 {bindings} bindings of the rejected rows, each failing the anchor range check");
}
