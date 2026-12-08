//! Adversarial regression tests: repaired dishonest witnesses against the constraints, the committed
//! tables, an operand-channel mirror and an independent transcription of the PIP (`spec`).
//!
//! Each search runs reduced by default; its `_full` form is `#[ignore]`d (run in release).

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
fn witness_cell(ctx: &Ctx, cell: usize, ov_in: Option<&Ov>, events: Option<&mut Vec<Events>>) -> Vec<Row> {
    let ovs: &[Ov] = match ov_in {
        Some(o) => std::slice::from_ref(o),
        None => &[],
    };
    let src: Vec<(usize, usize)> = (0..ctx.rpc()).map(|j| (cell, j)).collect();
    witness_cell_x(ctx, cell, &src, ovs, 0, events)
}

/// Physical position `j` of cell `phys` holds the schedule columns and operands of honest
/// row `src[j] = (cell, row)`; overrides at several rows. `final_mode` 0: IS_CELL_FINAL travels with
/// the row; 1: it stays positional. The accumulator, the census and the skip count follow the
/// physical order and reset after every row flagged final (the forger's best repair).
fn witness_cell_x(
    ctx: &Ctx,
    phys: usize,
    src: &[(usize, usize)],
    ovs: &[Ov],
    final_mode: u8,
    mut events: Option<&mut Vec<Events>>,
) -> Vec<Row> {
    let rpc = ctx.rpc();
    let none = Ov::at(usize::MAX);
    let mut cell_ov = Ov::at(usize::MAX);
    for o in ovs {
        cell_ov.e_cell_delta += o.e_cell_delta;
    }
    let cell_ov = &cell_ov;
    let mut finals: Vec<bool> = Vec::new();
    let mut out_rows: Vec<Row> = Vec::with_capacity(rpc);
    let mut acc: (i128, i128, i128) = (0, 0, 0);
    let mut census_in: Vec<CensusRow> = Vec::new();
    for j in 0..rpc {
        let mut ev = Events::default();
        let ov = ovs.iter().find(|o| o.row == j).unwrap_or(&none);
        let (sc, sj) = src[j];
        let honest: &View = ctx.rows[sc * rpc + sj].borrow();
        let positional: &View = ctx.rows[phys * rpc + j].borrow();
        let (a, b, la, lb) = ctx.cell_operands(sc);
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
        if final_mode == 1 {
            v.is_cell_final = positional.is_cell_final;
            v.cell_step_inv = if positional.is_cell_final == F::ONE {
                F::ZERO
            } else {
                (v.cell_step - F::from_canonical_usize(rpc - 1))
                    .try_inverse()
                    .unwrap_or(F::ZERO)
            };
        }
        let is_final = v.is_cell_final == F::ONE;
        finals.push(is_final);

        let mut ca: Vec<u8> = a[sj * 32..sj * 32 + 32].to_vec();
        let mut cb: Vec<u8> = b[sj * 32..sj * 32 + 32].to_vec();
        let mut lam_a: Vec<u64> = la[sj * 32..sj * 32 + 32].to_vec();
        let mut lam_b: Vec<u64> = lb[sj * 32..sj * 32 + 32].to_vec();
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
        if is_final {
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
    // Census post-pass with the smallest admissible claims, per run of rows ending at a final flag.
    let mut start = 0usize;
    while start < rpc {
        let mut end = start;
        while end < rpc - 1 && !finals[end] {
            end += 1;
        }
        let mut e_cell = 0i128;
        for (_, binades, steps) in &census_in[start..=end] {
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
        for j in start..=end {
            let row = &mut out_rows[j];
            let ov = ovs.iter().find(|o| o.row == j).unwrap_or(&none);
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
        start = end + 1;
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
/// any exported value, or `None` if it may not. These are the free columns.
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
// The committed tables and the native model against the independent transcription
// ==================================================================================================

fn check_tables_and_model(steps: usize) {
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
    println!("tables: committed TensixAlign rows equal to the transcription: {rows}; rejected-code rows unbindable");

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
    println!("tables: step_bits == transcription on {checked} random steps");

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
        println!("tables: transcription reproduces the model vectors: {steps} steps, {cells} cells");
    }
}

#[test]
fn committed_tables_and_native_model_match_the_specification() {
    check_tables_and_model(50_000);
}

#[test]
#[ignore = "heavy: 2,000,000 random steps"]
fn committed_tables_and_native_model_match_the_specification_full() {
    check_tables_and_model(2_000_000);
}

// ==================================================================================================
// Honest traces: checker sanity, generator equivalence, spec results and census, coverage
// ==================================================================================================
#[test]
fn honest_traces_are_accepted_and_match_the_specification() {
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
    println!("honest: events over {} honest traces: {total:?}", contexts().len());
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
// Single-column mutation sweep on honest rows
// ==================================================================================================
fn sweep_single_columns(stride: usize) {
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
    println!(
        "mutations: single-column mutations tried {tried} on {rows_used} rows, rejected {rejected}; accepted (free columns):"
    );
    for ((name, why), count) in &accepted {
        println!("mutations:   {name:<32} {why:<40} {count}");
    }
    assert!(rejected > tried * 9 / 10);
}

#[test]
fn single_column_mutations_are_rejected() {
    sweep_single_columns(151);
}

#[test]
#[ignore = "heavy: about 1.6 million mutations"]
fn single_column_mutations_are_rejected_full() {
    sweep_single_columns(7);
}

// ==================================================================================================
// Cheat + repair search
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
fn targeted_cheats(per_kind: usize, multi: usize) {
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
    print_tallies("cheats", &stats);
    for (kind, t) in by_kind.iter().enumerate() {
        assert!(
            t.tried as usize == per_kind && t.tried - t.noop >= 10,
            "{}: {t:?}",
            KIND_NAMES[kind]
        );
    }
}

#[test]
fn repaired_cheats_of_every_kind_are_rejected() {
    targeted_cheats(1_000, 10_000);
}

/// Random search: 1 to 3 cheats per trial, uniformly random sites.
#[test]
#[ignore = "heavy: 3,000,000 random trials"]
fn random_repaired_cheats_are_rejected_full() {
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
    print_tallies("cheats", &stats);
    println!("cheats: trials {trials}");
}

// ==================================================================================================
// Exhaustive enumeration of the discrete prover decisions of a row
// ==================================================================================================
fn enumerate_row_decisions(units: &[(usize, usize, usize)]) {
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
        "decisions: rows {}: lanes {lanes}, steps {steps}; anchor/live {anchors:?}; X {xs:?}; decision tuples {decisions:?} \
         (accepted on zero steps, where the tuple is a don't-care: {zero_accepts})",
        units.len()
    );
}

#[test]
fn row_decisions_admit_only_the_honest_choice() {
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
    enumerate_row_decisions(&units);
}

#[test]
#[ignore = "heavy: about 3.6 million candidates"]
fn row_decisions_admit_only_the_honest_choice_full() {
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
    enumerate_row_decisions(&units);
}

// ==================================================================================================
// Term value uniqueness over the field
// ==================================================================================================

/// For `2x + P = 2P*Y + r'` with `r' in [0, 2P)` and `Y + 2^28 = lo + 2^13*m`, `lo, m < 2^16`:
/// only the Euclidean floor is admissible. Exhaustive in `r'` up to `P = 2^exhaustive_max`.
fn probe_term_remainders(exhaustive_max: u32, xs_small: usize, xs_large: usize, probes: usize) {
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
    println!("terms: remainder candidates probed: {checked}; the admissible Y was always the Euclidean floor");
}

#[test]
fn term_values_are_unique_over_the_field() {
    probe_term_remainders(12, 8, 6, 5_000);
}

#[test]
#[ignore = "heavy: about 21 million remainders"]
fn term_values_are_unique_over_the_field_full() {
    probe_term_remainders(12, 40, 6, 200_000);
}

// ==================================================================================================
// Every tie and every rounding decision of a row
// ==================================================================================================
fn rounding_alternatives(sites: &[(usize, usize, usize)]) -> BTreeMap<String, Tally> {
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
    print_tallies("rounding", &stats);
    for (name, t) in &stats {
        assert_eq!(t.accepted, 0, "{name}: {t:?}");
    }
    stats
}

#[test]
fn rounding_alternatives_are_rejected_on_special_rows() {
    let sites = selected_rows(53);
    assert!(sites.len() >= 300, "{}", sites.len());
    let stats = rounding_alternatives(&sites);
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
fn rounding_alternatives_are_rejected_on_every_row_full() {
    let sites = selected_rows(1);
    rounding_alternatives(&sites);
}

// ==================================================================================================
// The census cannot be understated
// ==================================================================================================
fn lower_census(cell_stride: usize) -> u64 {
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
    print_tallies("census", &stats);
    for (name, t) in &stats {
        assert_eq!(t.accepted, 0, "{name}: {t:?}");
        assert!(t.tried > t.noop, "{name}: only no-ops");
    }
    rows_covered
}

#[test]
fn census_cannot_be_understated() {
    let rows = lower_census(7);
    assert!(rows >= 300, "{rows}");
}

#[test]
#[ignore = "heavy: every cell, about 92,000 trials"]
fn census_cannot_be_understated_full() {
    lower_census(1);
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
// Operands the PIP rejects (0x7F / 0xFF) cannot be bound
// ==================================================================================================
#[test]
fn rejected_codes_fail_a_lookup() {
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
    println!("rejected-codes: filler row: unserved lookups {failures:?} on {failed_tables:?}");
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
    println!("rejected-codes: {bindings} bindings of the rejected rows, each failing the anchor range check");
}

// ==================================================================================================
// Forgeries spanning several rows or cells, the schedule, phantom rows, registration
// ==================================================================================================
mod cross_row {
    use std::collections::BTreeSet;

    use super::*;
    use crate::v4::api::public_params::Device;
    use crate::v4::circuit::ctl::{Table, all_cross_table_lookups, lut_inventories, lut_tables};
    use crate::v4::circuit::matmul_b200_stark::stark::{MatmulScheduleView, eval_matmul_schedule_constraints};
    use crate::v4::circuit::scale_stark::stark::ScaleProgram;
    use crate::v4::circuit::utils::native_evaluator::NativeEvaluator;

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
    struct Verdict {
        schedule: bool,
        constraint: bool,
        lookup: bool,
        operand: bool,
    }

    impl Verdict {
        fn accepted(&self) -> bool {
            !(self.constraint || self.lookup || self.operand)
        }
    }

    fn schedule_of(v: &View) -> MatmulScheduleView<F> {
        MatmulScheduleView {
            is_cell_final: v.is_cell_final,
            is_padding: v.is_padding,
            cell_step: v.cell_step,
            cell_step_inv: v.cell_step_inv,
            out_row: v.out_row,
            out_col: v.out_col,
            padding_onset_inv: v.padding_onset_inv,
            operand_index_base_a: v.operand_index_base_a,
            operand_index_base_b: v.operand_index_base_b,
            col_carry: v.col_carry,
            col_carry_inv: v.col_carry_inv,
        }
    }

    /// Whether the shared schedule constraints alone reject the frame.
    fn schedule_bad(ctx: &Ctx, i: usize, lv: &Row, nv: &Row) -> bool {
        let n = ctx.rows.len();
        let mut consumer = ConstraintConsumer::<F>::new(
            vec![
                F::from_canonical_u64(0x1357_9BDF_0246_8ACE),
                F::from_canonical_u64(0x0F1E_2D3C_4B5A_6978),
            ],
            F::from_bool(i != n - 1),
            F::from_bool(i == 0),
            F::from_bool(i == n - 1),
        );
        let (l, x): (&View, &View) = (lv.borrow(), nv.borrow());
        {
            let mut eval = NativeEvaluator::new(&mut consumer);
            eval_matmul_schedule_constraints(&schedule_of(l), &schedule_of(x), &ctx.pis, &mut eval);
        }
        consumer.accumulators().into_iter().any(|acc| acc != F::ZERO)
    }

    /// Every check on a set of replaced rows (global index -> row), without early exit.
    fn judge(ctx: &Ctx, new_rows: &BTreeMap<usize, Row>) -> Verdict {
        let n = ctx.rows.len();
        let get = |i: usize| -> &Row { new_rows.get(&i).unwrap_or(&ctx.rows[i]) };
        let mut verdict = Verdict::default();
        let mut frames = BTreeSet::new();
        for (&i, r) in new_rows {
            verdict.lookup |= ctx.lookup_bad(r).is_some();
            verdict.operand |= ctx.operand_bad(r);
            frames.insert(i);
            frames.insert((i + n - 1) % n);
        }
        for i in frames {
            verdict.constraint |= ctx.frame_bad(i, get(i), get((i + 1) % n));
            verdict.schedule |= schedule_bad(ctx, i, get(i), get((i + 1) % n));
        }
        verdict
    }

    fn cell_map(ctx: &Ctx, cell: usize, rows: Vec<Row>) -> BTreeMap<usize, Row> {
        let base = cell * ctx.rpc();
        rows.into_iter().enumerate().map(|(j, r)| (base + j, r)).collect()
    }

    /// The operand tuples `(key, packed codes, lambda, lambda)` a set of rows sends, as a sorted multiset.
    fn operand_multiset(rows: &[Row]) -> Vec<[u64; 4]> {
        let mut out = Vec::new();
        for row in rows {
            let v: &View = row.borrow();
            if v.is_padding == F::ONE {
                continue;
            }
            for (base, codes, lambdas) in [
                (v.operand_index_base_a, &v.operand_codes_a, &v.lambda_a),
                (v.operand_index_base_b, &v.operand_codes_b, &v.lambda_b),
            ] {
                for i in 0..16 {
                    out.push([
                        fu(base + v.cell_step * F::from_canonical_u64(32) + F::from_canonical_u64(2 * i as u64)),
                        fu(codes[2 * i] + F::from_canonical_u64(256) * codes[2 * i + 1]),
                        fu(lambdas[2 * i]),
                        fu(lambdas[2 * i + 1]),
                    ]);
                }
            }
        }
        out.sort_unstable();
        out
    }

    /// The cell-result tuples a set of rows exports: `(W*row + col, lo, hi, skips)`.
    fn result_tuples(ctx: &Ctx, rows: &[Row]) -> Vec<[u64; 4]> {
        let w = F::from_canonical_usize(ctx.program.w);
        let mut out = Vec::new();
        for row in rows {
            let v: &View = row.borrow();
            if v.is_cell_final * (F::ONE - v.is_padding) != F::ZERO {
                out.push([
                    fu(v.out_row * w + v.out_col),
                    fu(v.cell_result_f32_lo),
                    fu(v.cell_result_f32_hi),
                    fu(v.cell_skips),
                ]);
            }
        }
        out.sort_unstable();
        out
    }

    fn big_contexts() -> Vec<&'static Ctx> {
        contexts().iter().filter(|c| c.program.k >= 128).collect()
    }

    // ------------------------------------------------------------------------------------------
    // The honest schedule; the last row; what the wrap binds
    // ------------------------------------------------------------------------------------------
    #[test]
    fn schedule_facts_hold_on_honest_traces() {
        let mut padded = 0;
        for ctx in contexts() {
            let n = ctx.rows.len();
            let (rpc, cells) = (ctx.rpc(), ctx.cells());
            let last: &View = ctx.rows[n - 1].borrow();
            assert_eq!(last.is_cell_final, F::ONE, "{}", ctx.name);
            padded += (n > cells * rpc) as usize;
            // Exports: one tuple per live cell, keyed 0..cells, from cell-final rows only.
            let tuples = result_tuples(ctx, &ctx.rows);
            assert_eq!(tuples.len(), cells);
            for (c, t) in tuples.iter().enumerate() {
                assert_eq!(t[0], c as u64);
            }
            // Operand keys: every A pair key w times, every B pair key h times, nothing from phantom rows.
            let ops = operand_multiset(&ctx.rows);
            let (h, w, k) = (ctx.program.h, ctx.program.w, ctx.program.k);
            assert_eq!(ops.len(), cells * rpc * 32);
            let mut count: BTreeMap<u64, usize> = BTreeMap::new();
            for t in &ops {
                *count.entry(t[0]).or_default() += 1;
            }
            assert_eq!(count.len(), (h + w) * k / 2);
            for (&key, &c) in &count {
                assert_eq!(c, if key < (h * k) as u64 { w } else { h }, "{} key {key}", ctx.name);
            }
            // Phantom rows: no filter of the two main channels is on; every lookup they make is served.
            for i in cells * rpc..n {
                let v: &View = ctx.rows[i].borrow();
                assert_eq!(v.is_padding, F::ONE);
                assert_eq!(v.is_cell_final, F::ONE);
                assert!(ctx.lookup_bad(&ctx.rows[i]).is_none());
            }
        }
        assert!(padded >= 3, "padded traces present");
        println!("schedule: contexts {} (padded {padded})", contexts().len());
    }

    // ------------------------------------------------------------------------------------------
    // Schedule-carrying permutations (both channel multisets unchanged)
    // ------------------------------------------------------------------------------------------
    #[test]
    fn row_permutations_inside_and_across_cells_are_rejected() {
        let mut rng = Rng(0x5EED_0003);
        let mut stats: BTreeMap<String, BTreeMap<Verdict, u64>> = BTreeMap::new();
        let mut wrong_words = 0u64;
        let mut trials = 0u64;
        let ctxs = big_contexts();
        for round in 0..6000 {
            let ctx = ctxs[round % ctxs.len()];
            let rpc = ctx.rpc();
            let cell = rng.below(ctx.cells() as u64) as usize;
            let kind = round % 7;
            let final_mode = (round / 7 % 2) as u8;
            let mut src: Vec<(usize, usize)> = (0..rpc).map(|j| (cell, j)).collect();
            let mut second: Option<(usize, Vec<(usize, usize)>)> = None;
            let name = match kind {
                0 => {
                    let (x, y) = (rng.below(rpc as u64) as usize, rng.below(rpc as u64) as usize);
                    src.swap(x, y);
                    "swap two rows of a cell"
                }
                1 => {
                    let x = rng.below(rpc as u64 - 1) as usize;
                    src.swap(x, x + 1);
                    "swap adjacent rows of a cell"
                }
                2 => {
                    src.rotate_left(1 + rng.below(rpc as u64 - 1) as usize);
                    "rotate the rows of a cell"
                }
                3 => {
                    src.reverse();
                    "reverse the rows of a cell"
                }
                4 => {
                    let x = rng.below(rpc as u64) as usize;
                    let y = rng.below(rpc as u64) as usize;
                    src[x] = (cell, y);
                    "repeat one row, drop another"
                }
                5 => {
                    // Same step of two cells exchanged, coordinates and bases travelling with the rows.
                    let other = (cell + 1 + rng.below(ctx.cells() as u64 - 1) as usize) % ctx.cells();
                    let x = rng.below(rpc as u64) as usize;
                    let mut src2: Vec<(usize, usize)> = (0..rpc).map(|j| (other, j)).collect();
                    src[x] = (other, x);
                    src2[x] = (cell, x);
                    second = Some((other, src2));
                    "exchange one step between two cells"
                }
                _ => {
                    // Two whole cells exchanged with their coordinates (harmless if it were accepted).
                    let other = (cell + 1 + rng.below(ctx.cells() as u64 - 1) as usize) % ctx.cells();
                    let src2: Vec<(usize, usize)> = (0..rpc).map(|j| (cell, j)).collect();
                    src = (0..rpc).map(|j| (other, j)).collect();
                    second = Some((other, src2));
                    "exchange two whole cells"
                }
            };
            let mut new_rows = cell_map(ctx, cell, witness_cell_x(ctx, cell, &src, &[], final_mode, None));
            let mut honest: Vec<Row> = ctx.honest_rows(cell).to_vec();
            if let Some((other, src2)) = &second {
                new_rows.extend(cell_map(
                    ctx,
                    *other,
                    witness_cell_x(ctx, *other, src2, &[], final_mode, None),
                ));
                honest.extend_from_slice(ctx.honest_rows(*other));
            }
            let forged: Vec<Row> = new_rows.values().copied().collect();
            let honest_sorted = {
                let mut all: Vec<Row> = Vec::new();
                for &i in new_rows.keys() {
                    all.push(ctx.rows[i]);
                }
                all
            };
            if forged == honest_sorted {
                continue;
            }
            trials += 1;
            // Kind 4 changes the operand multiset; all others keep it (the CTL alone cannot see them).
            let same_operands = operand_multiset(&forged) == operand_multiset(&honest_sorted);
            assert_eq!(same_operands, kind != 4, "{name}");
            let verdict = judge(ctx, &new_rows);
            if result_tuples(ctx, &forged) != result_tuples(ctx, &honest_sorted) {
                wrong_words += 1;
            }
            *stats
                .entry(format!(
                    "{name} / final {}",
                    if final_mode == 0 { "travels" } else { "positional" }
                ))
                .or_default()
                .entry(verdict)
                .or_default() += 1;
            assert!(
                !verdict.accepted(),
                "{name}: ctx '{}' cell {cell} src {src:?} accepted",
                ctx.name
            );
            assert!(verdict.schedule, "{name}: not rejected by the schedule: {verdict:?}");
        }
        for (k, v) in &stats {
            for (verdict, n) in v {
                println!("permutations: {k:<58} {n:>6} {verdict:?}");
            }
        }
        println!("permutations: effective trials {trials}, of which exported tuples differ from honest: {wrong_words}");
    }

    // ------------------------------------------------------------------------------------------
    // Cell length (fewer or more rows), flags, phantom rows
    // ------------------------------------------------------------------------------------------
    #[test]
    fn cell_boundary_and_phantom_row_forgeries_are_rejected() {
        let mut stats: BTreeMap<&'static str, (u64, u64)> = BTreeMap::new();
        let mut harmless: BTreeMap<&'static str, u64> = BTreeMap::new();
        let mut rng = Rng(0x5EED_0033);
        for ctx in contexts() {
            let n = ctx.rows.len();
            let (rpc, cells) = (ctx.rpc(), ctx.cells());
            let live = rpc * cells;
            let mut run = |name: &'static str, new_rows: BTreeMap<usize, Row>, may_accept: bool| {
                if new_rows.iter().all(|(&i, r)| *r == ctx.rows[i]) {
                    return;
                }
                let verdict = judge(ctx, &new_rows);
                let e = stats.entry(name).or_default();
                e.0 += 1;
                if verdict.accepted() {
                    e.1 += 1;
                    assert!(may_accept, "{name}: ctx '{}' rows {:?} accepted", ctx.name, new_rows.keys());
                    // Accepted variants must leave both main channels untouched.
                    let mut all = ctx.rows.clone();
                    for (&i, r) in &new_rows {
                        all[i] = *r;
                    }
                    assert_eq!(operand_multiset(&all), operand_multiset(&ctx.rows), "{name}");
                    assert_eq!(result_tuples(ctx, &all), result_tuples(ctx, &ctx.rows), "{name}");
                    *harmless.entry(name).or_default() += 1;
                }
            };
            for _ in 0..40 {
                let cell = rng.below(cells as u64) as usize;
                let base = cell * rpc;
                if rpc >= 2 {
                    // A cell closed early: the flag raised at a middle row, accumulator, census and count
                    // reset after it, the step counter either restarting or running on.
                    let j = rng.below(rpc as u64 - 1) as usize;
                    for restart in [false, true] {
                        let src: Vec<(usize, usize)> = (0..rpc).map(|x| (cell, x)).collect();
                        let mut rows = ctx.honest_rows(cell).to_vec();
                        {
                            let v: &mut View = rows[j].borrow_mut();
                            v.is_cell_final = F::ONE;
                        }
                        // Rebuild with the flag in place: witness_cell_x reads flags from honest rows, so
                        // patch a private copy of the context rows instead.
                        let _ = src;
                        let mut acc_reset = rows.clone();
                        // Re-witness the tail from a zero accumulator by borrowing another honest prefix:
                        // rows j+1.. are recomputed with acc_in = 0 through the generator below.
                        let tail = rewitness_tail(ctx, cell, j + 1, restart);
                        for (x, r) in tail.into_iter().enumerate() {
                            acc_reset[j + 1 + x] = r;
                        }
                        // Head: census and count of rows 0..=j recomputed as a cell of their own.
                        let head = rewitness_head(ctx, cell, j);
                        for (x, r) in head.into_iter().enumerate() {
                            acc_reset[x] = r;
                        }
                        run(
                            if restart {
                                "cell closed early, step counter restarts"
                            } else {
                                "cell closed early, step counter runs on"
                            },
                            cell_map(ctx, cell, acc_reset),
                            false,
                        );
                    }
                    // The final flag suppressed on the last row of a cell (two cells merged).
                    let mut row = ctx.rows[base + rpc - 1];
                    {
                        let v: &mut View = row.borrow_mut();
                        v.is_cell_final = F::ZERO;
                        v.cell_step_inv = F::ZERO;
                    }
                    run(
                        "final flag suppressed on a cell's last row",
                        BTreeMap::from([(base + rpc - 1, row)]),
                        false,
                    );
                }
                // Non-final row: arbitrary cell word (not exported).
                if rpc >= 2 {
                    let j = rng.below(rpc as u64 - 1) as usize;
                    let mut row = ctx.rows[base + j];
                    {
                        let v: &mut View = row.borrow_mut();
                        v.cell_result_f32_lo = F::from_canonical_u64(rng.below(1 << 16));
                        v.cell_result_f32_hi = F::from_canonical_u64(rng.below(1 << 16));
                    }
                    run("cell word on a non-final row", BTreeMap::from([(base + j, row)]), true);
                }
            }
            // Phantom rows.
            for _ in 0..40 {
                if n == live {
                    break;
                }
                let i = live + rng.below((n - live) as u64) as usize;
                let edit = |f: &dyn Fn(&mut View)| {
                    let mut row = ctx.rows[i];
                    f(row.borrow_mut());
                    BTreeMap::from([(i, row)])
                };
                run("phantom row claims to be live", edit(&|v| v.is_padding = F::ZERO), false);
                run("phantom row not cell-final", edit(&|v| v.is_cell_final = F::ZERO), false);
                run(
                    "phantom row with a skip flag",
                    edit(&|v| {
                        v.skip_flag[3] = F::ONE;
                        v.cell_skips = F::ONE;
                        v.cell_nonzero = F::ONE;
                    }),
                    false,
                );
                run(
                    "phantom row with a skip count",
                    edit(&|v| v.cell_skips = F::from_canonical_u64(5)),
                    false,
                );
                run(
                    "phantom row with an incoming accumulator",
                    edit(&|v| {
                        v.acc_in_exponent = F::from_canonical_u64(130);
                        v.acc_in_significand = F::from_canonical_u64(1 << 23);
                    }),
                    false,
                );
                run(
                    "phantom row with a live product",
                    edit(&|v| {
                        v.operand_codes_a[0] = F::from_canonical_u64(0x38);
                        v.operand_codes_b[0] = F::from_canonical_u64(0x38);
                        let (al, e, _, _, bn) = tensix_align_row(0x38, 0x38, 0);
                        v.aligned_products[0] = fi(al as i128);
                        v.product_exponents[0] = F::from_canonical_u64(e);
                        v.product_binades[0] = F::from_canonical_u64(bn);
                    }),
                    false,
                );
                run(
                    "phantom row with zero-product codes and lambdas",
                    edit(&|v| {
                        v.operand_codes_a[5] = F::from_canonical_u64(0x45);
                        v.operand_codes_b[5] = F::from_canonical_u64(0x80);
                        v.lambda_a[5] = F::from_canonical_u64(1 << 40);
                    }),
                    true,
                );
                run(
                    "phantom row with a cell word",
                    edit(&|v| v.cell_result_f32_hi = F::from_canonical_u64(0x4242)),
                    true,
                );
                run(
                    "phantom row with a census (E_CELL, grids, NZ; lambdas chosen to certify)",
                    edit(&|v| {
                        v.e_cell = F::from_canonical_u64(200);
                        v.cell_nonzero = F::ONE;
                        for l in 0..4 {
                            v.lanes[l].grid = F::from_canonical_u64(200);
                        }
                        for x in 0..32 {
                            v.lambda_a[x] = F::from_canonical_u64(40_000);
                            v.lambda_b[x] = F::from_canonical_u64(40_000);
                        }
                    }),
                    true,
                );
            }
            // Boundary frames: last live row -> first phantom row, and the wrap.
            if n > live {
                let mut row = ctx.rows[live];
                {
                    let prev: &View = ctx.rows[live - 1].borrow();
                    let (s, e, d) = (
                        prev.steps[1].out_sign,
                        prev.steps[1].out_exponent,
                        prev.steps[1].out_significand,
                    );
                    let v: &mut View = row.borrow_mut();
                    v.acc_in_sign = s;
                    v.acc_in_exponent = e;
                    v.acc_in_significand = d;
                }
                run(
                    "first phantom row inherits the last cell's accumulator",
                    BTreeMap::from([(live, row)]),
                    false,
                );
            }
            let mut row0 = ctx.rows[0];
            {
                let last: &View = ctx.rows[n - 1].borrow();
                let e = last.e_cell;
                let v: &mut View = row0.borrow_mut();
                v.acc_in_exponent = F::from_canonical_u64(127);
                v.acc_in_significand = F::from_canonical_u64(1 << 23);
                let _ = e;
            }
            run("row 0 starts from a non-zero accumulator", BTreeMap::from([(0, row0)]), false);
            let mut last = ctx.rows[n - 1];
            {
                let v: &mut View = last.borrow_mut();
                v.is_cell_final = F::ZERO;
                v.cell_step_inv = F::ZERO;
            }
            run("last trace row not cell-final", BTreeMap::from([(n - 1, last)]), false);
        }
        for (k, (tried, accepted)) in &stats {
            println!("boundaries: {k:<72} tried {tried:>5} accepted {accepted:>5}");
        }
        for (k, n) in &harmless {
            println!("boundaries: accepted with both channel multisets unchanged: {k} ({n})");
        }
    }

    /// Rows `from..` of `cell` recomputed from a zero accumulator, with their own census and count;
    /// `restart` makes the step counter (and the operand key with it) start again at 0.
    fn rewitness_tail(ctx: &Ctx, cell: usize, from: usize, restart: bool) -> Vec<Row> {
        let rpc = ctx.rpc();
        let (a, b, la, lb) = ctx.cell_operands(cell);
        let len = rpc - from;
        let mut rows = vec![[F::ZERO; NUM_MATMUL_TENSIX_COLUMNS]; len];
        let mut acc = Fp32Triple::ZERO;
        let mut e_cell = 0u64;
        let mut anchors = Vec::new();
        for x in 0..len {
            let j = if restart { x } else { from + x };
            let mut view = View::default();
            let (out, lanes, bin) = fill_row_arithmetic(&mut view, &a[j * 32..j * 32 + 32], &b[j * 32..j * 32 + 32], acc);
            let honest: &View = ctx.rows[cell * rpc + from + x].borrow();
            view.is_cell_final = honest.is_cell_final;
            view.is_padding = honest.is_padding;
            view.cell_step = F::from_canonical_usize(j);
            view.cell_step_inv = (view.cell_step - F::from_canonical_usize(rpc - 1))
                .try_inverse()
                .unwrap_or(F::ZERO);
            view.out_row = honest.out_row;
            view.out_col = honest.out_col;
            view.padding_onset_inv = honest.padding_onset_inv;
            view.operand_index_base_a = honest.operand_index_base_a;
            view.operand_index_base_b = honest.operand_index_base_b;
            view.col_carry = honest.col_carry;
            view.col_carry_inv = honest.col_carry_inv;
            for i in 0..32 {
                view.lambda_a[i] = F::from_canonical_u64(la[j * 32 + i]);
                view.lambda_b[i] = F::from_canonical_u64(lb[j * 32 + i]);
            }
            if x == len - 1 {
                let bits = out.to_bits() as u64;
                view.cell_result_f32_lo = F::from_canonical_u64(bits & 0xFFFF);
                view.cell_result_f32_hi = F::from_canonical_u64(bits >> 16);
            }
            acc = out;
            e_cell = e_cell.max(bin);
            anchors.push(lanes);
            rows[x] = view.into();
        }
        census_pass(&mut rows, e_cell, &anchors);
        rows
    }

    /// Rows `0..=to` of `cell` as a cell of their own: the word of the partial sum at row `to`.
    fn rewitness_head(ctx: &Ctx, cell: usize, to: usize) -> Vec<Row> {
        let rpc = ctx.rpc();
        let mut rows: Vec<Row> = ctx.honest_rows(cell)[..=to].to_vec();
        let mut e_cell = 0u64;
        let mut anchors = Vec::new();
        for row in rows.iter_mut() {
            let v: &mut View = row.borrow_mut();
            for i in 0..32 {
                e_cell = e_cell.max(fu(v.product_binades[i]));
            }
            for s in 0..2 {
                if v.steps[s].sum_is_zero == F::ZERO {
                    e_cell = e_cell.max(fu(v.steps[s].out_exponent) + 12);
                }
            }
            anchors.push(core::array::from_fn(|l| fu(v.lanes[l].anchor)));
        }
        {
            let v: &mut View = rows[to].borrow_mut();
            v.is_cell_final = F::ONE;
            let st = &v.steps[1];
            let word = if st.sum_is_zero == F::ONE {
                0
            } else {
                (fu(st.out_sign) << 31) | (fu(st.out_exponent) << 23) | (fu(st.out_significand) - (1 << 23))
            };
            v.cell_result_f32_lo = F::from_canonical_u64(word & 0xFFFF);
            v.cell_result_f32_hi = F::from_canonical_u64(word >> 16);
        }
        let _ = rpc;
        census_pass(&mut rows, e_cell, &anchors);
        rows
    }

    fn census_pass(rows: &mut [Row], e_cell: u64, anchors: &[[u64; 4]]) {
        let mut skips = 0u64;
        for (row, anchor) in rows.iter_mut().zip(anchors) {
            let v: &mut View = row.borrow_mut();
            v.e_cell = F::from_canonical_u64(e_cell);
            v.cell_nonzero = F::from_bool(e_cell != 0);
            for l in 0..4 {
                let g = if e_cell == 0 {
                    0
                } else if anchor[l] == 0 {
                    e_cell
                } else {
                    (anchor[l] + 128).max(e_cell)
                };
                v.lanes[l].grid = F::from_canonical_u64(g);
                for i in 8 * l..8 * l + 8 {
                    let lam = fu(v.lambda_a[i]) + fu(v.lambda_b[i]);
                    let skip = g != 0 && lam < 128 * g + 45952;
                    v.skip_flag[i] = F::from_bool(skip);
                    skips += skip as u64;
                }
            }
            v.cell_skips = F::from_canonical_u64(skips);
        }
    }

    // ------------------------------------------------------------------------------------------
    // Two-row and three-row repaired cheats (k >= 128)
    // ------------------------------------------------------------------------------------------
    fn attempt_multi(ctx: &Ctx, cell: usize, ovs: &[Ov], tally: &mut Tally, what: &str) -> bool {
        let src: Vec<(usize, usize)> = (0..ctx.rpc()).map(|j| (cell, j)).collect();
        let rows = witness_cell_x(ctx, cell, &src, ovs, 0, None);
        tally.tried += 1;
        if rows == ctx.honest_rows(cell) {
            tally.noop += 1;
            return false;
        }
        if ctx.check_cell(cell, ovs[0].row, &rows).is_err() {
            tally.rejected += 1;
            return false;
        }
        tally.accepted += 1;
        let (word, skips) = exports(&rows);
        let (honest_word, honest_skips) = exports(ctx.honest_rows(cell));
        assert!(
            word == honest_word && skips >= honest_skips,
            "{what}: ctx '{}' cell {cell}: accepted export {word:08x}/{skips} vs honest {honest_word:08x}/{honest_skips}; {ovs:?}",
            ctx.name
        );
        assert_benign(ctx, cell, &rows, what);
        true
    }

    fn distinct_rows(rng: &mut Rng, rpc: usize, count: usize, adjacent: bool) -> Vec<usize> {
        if adjacent {
            let first = rng.below((rpc - count + 1) as u64) as usize;
            return (first..first + count).collect();
        }
        let mut rows: Vec<usize> = Vec::new();
        while rows.len() < count {
            let r = rng.below(rpc as u64) as usize;
            if !rows.contains(&r) {
                rows.push(r);
            }
        }
        rows.sort_unstable();
        rows
    }

    fn multi_row_cheats(random_per_count: usize, targeted: usize) {
        let ctxs = big_contexts();
        assert!(ctxs.iter().all(|c| c.rpc() >= 4));
        let mut rng = Rng(0x7E_2026_1208);
        let mut stats: BTreeMap<String, Tally> = BTreeMap::new();
        let mut effective_rows: BTreeMap<usize, u64> = BTreeMap::new();
        for count in [2usize, 3] {
            let mut tally = Tally::default();
            for n in 0..random_per_count {
                let ctx = ctxs[rng.below(ctxs.len() as u64) as usize];
                let cell = rng.below(ctx.cells() as u64) as usize;
                let rows = distinct_rows(&mut rng, ctx.rpc(), count, n % 2 == 0);
                let ovs: Vec<Ov> = rows
                    .iter()
                    .map(|&r| {
                        let mut ov = Ov::at(r);
                        for _ in 0..1 + rng.below(2) {
                            apply_kind(rng.below(NUM_KINDS as u64) as usize, &mut ov, &mut rng);
                        }
                        ov
                    })
                    .collect();
                // Count trials in which every cheated row really differs from the honest row.
                let src: Vec<(usize, usize)> = (0..ctx.rpc()).map(|j| (cell, j)).collect();
                let forged = witness_cell_x(ctx, cell, &src, &ovs, 0, None);
                let differing = rows.iter().filter(|&&r| forged[r] != ctx.honest_rows(cell)[r]).count();
                *effective_rows.entry(10 * count + differing).or_default() += 1;
                attempt_multi(ctx, cell, &ovs, &mut tally, "random multi-row cheat");
            }
            stats.insert(format!("random kinds at {count} rows"), tally);
        }
        // Targeted compensations across rows.
        let names = [
            "T01 out significand +d at row j, acc_in -d at row j+1",
            "T02 out exponent +d at row j, acc_in -d at row j+1",
            "T03 out sign flipped at row j, acc_in sign restored at row j+1",
            "T04 step-1 lane term +d at row j, step-0 acc term -+d at row j+1",
            "T05 acc_in +d at row j, acc_in -d at row j+1 (two breaks of the chain)",
            "T06 E_CELL lowered on a run of rows",
            "T07 E_CELL lowered on every row but the one that needs it (three rows)",
            "T08 cell_skips -1 at row j, +1 at row j' (dip hidden before the export)",
            "T09 skip flags cleared at row j, count restored at row j'",
            "T10 skip flag cleared at two rows (count follows the flags)",
            "T11 cell_nonzero = 0 on a run of rows, their flags cleared",
            "T12 grids lowered on two rows",
            "T13 step-1 zero flag flipped at row j, acc_in forced at row j+1",
            "T14 step-1 round_up flipped at row j, acc_in -+1 at row j+1",
            "T15 carry flipped at row j, acc_in exponent -+1 at row j+1",
            "T16 width +-1 at row j step 1, X -+1 at row j+1 step 0",
            "T17 anchor +d in the last lane of row j, anchor -d in the first lane of row j+1",
            "T18 acc term at row j step 1 rounded otherwise, lane term at row j+1 step 0 compensating",
        ];
        for (kind, name) in names.iter().enumerate() {
            let mut tally = Tally::default();
            for _ in 0..targeted {
                let ctx = ctxs[rng.below(ctxs.len() as u64) as usize];
                let cell = rng.below(ctx.cells() as u64) as usize;
                let rpc = ctx.rpc();
                let j = rng.below(rpc as u64 - 2) as usize;
                let d = (1 + rng.below(3) as i128) * if rng.coin() { 1 } else { -1 };
                let (mut a, mut b, mut c) = (Ov::at(j), Ov::at(j + 1), Ov::at(j + 2));
                let mut three = false;
                match kind {
                    0 => {
                        a.out_sig_delta[1] = d;
                        b.acc_in_delta[2] = -d;
                    }
                    1 => {
                        a.out_exp_delta[1] = d;
                        b.acc_in_delta[1] = -d;
                    }
                    2 => {
                        a.out_sign_flip[1] = true;
                        let honest: &View = ctx.rows[cell * rpc + j + 1].borrow();
                        b.acc_in_delta[0] = if honest.acc_in_sign == F::ONE { 1 } else { -1 };
                    }
                    3 => {
                        a.terms[2 + rng.below(2) as usize].y_delta = d;
                        b.terms[4].y_delta = if rng.coin() { d } else { -d };
                    }
                    4 => {
                        let comp = rng.below(3) as usize;
                        a.acc_in_delta[comp] = d;
                        b.acc_in_delta[comp] = -d;
                    }
                    5 => {
                        a.e_cell_row_delta = -1;
                        b.e_cell_row_delta = -1;
                        if rng.coin() {
                            c.e_cell_row_delta = -1;
                            three = true;
                        }
                    }
                    6 => {
                        a.e_cell_delta = -1;
                        b.e_cell_row_delta = 1;
                        c.e_cell_row_delta = 0;
                        three = true;
                    }
                    7 => {
                        a.cell_skips_delta = -1;
                        if rng.coin() {
                            b.cell_skips_delta = 1;
                        } else {
                            c.cell_skips_delta = 1;
                            three = true;
                        }
                    }
                    8 => {
                        a.skip_clear_all = true;
                        b.cell_skips_delta = 1 + rng.below(8) as i128;
                    }
                    9 => {
                        a.skip_clear = Some(rng.below(32) as usize);
                        b.skip_clear = Some(rng.below(32) as usize);
                        if rng.coin() {
                            c.skip_clear_all = true;
                            three = true;
                        }
                    }
                    10 => {
                        a.nz_set = Some(false);
                        a.skip_clear_all = true;
                        b.nz_set = Some(false);
                        b.skip_clear_all = true;
                    }
                    11 => {
                        a.grid_delta = [-1 - rng.below(3) as i128; 4];
                        b.grid_delta[rng.below(4) as usize] = -1;
                    }
                    12 => {
                        a.z_flip[1] = true;
                        b.acc_in_delta[rng.below(3) as usize] = d;
                    }
                    13 => {
                        a.ru_flip[1] = true;
                        b.acc_in_delta[2] = if rng.coin() { 1 } else { -1 };
                    }
                    14 => {
                        a.c_flip[1] = true;
                        b.acc_in_delta[1] = if rng.coin() { 1 } else { -1 };
                    }
                    15 => {
                        let e = if rng.coin() { 1 } else { -1 };
                        a.width_delta[1] = e;
                        b.x_delta[0] = -e;
                    }
                    16 => {
                        a.anchor_delta[3] = d;
                        b.anchor_delta[0] = -d;
                    }
                    _ => {
                        a.terms[5].y_mode = 1 + rng.below(6) as u8;
                        b.terms[rng.below(2) as usize].y_delta = d;
                    }
                }
                let ovs = if three { vec![a, b, c] } else { vec![a, b] };
                attempt_multi(ctx, cell, &ovs, &mut tally, name);
            }
            stats.insert((*name).to_owned(), tally);
        }
        print_tallies("multi-row", &stats);
        for (k, n) in &effective_rows {
            println!(
                "multi-row: random trials with {} cheated rows, {} of them differing from honest: {n}",
                k / 10,
                k % 10
            );
        }
    }

    #[test]
    fn multi_row_cheats_are_rejected() {
        multi_row_cheats(4_000, 300);
    }

    #[test]
    #[ignore = "heavy: 2 x 150,000 random and 18 x 6,000 targeted multi-row trials"]
    fn multi_row_cheats_are_rejected_full() {
        multi_row_cheats(150_000, 6_000);
    }

    // ------------------------------------------------------------------------------------------
    // Forgeries in which every row is valid on its own and only one transition is broken
    // ------------------------------------------------------------------------------------------
    /// Frames `(i, i+1)` touching the replaced rows that fail, and whether any row check fails.
    fn failing_frames(ctx: &Ctx, new_rows: &BTreeMap<usize, Row>) -> (Vec<usize>, bool) {
        let n = ctx.rows.len();
        let get = |i: usize| -> &Row { new_rows.get(&i).unwrap_or(&ctx.rows[i]) };
        let mut frames = BTreeSet::new();
        let mut row_bad = false;
        for (&i, r) in new_rows {
            row_bad |= ctx.lookup_bad(r).is_some() || ctx.operand_bad(r);
            frames.insert(i);
            frames.insert((i + n - 1) % n);
        }
        (
            frames
                .into_iter()
                .filter(|&i| ctx.frame_bad(i, get(i), get((i + 1) % n)))
                .collect(),
            row_bad,
        )
    }

    fn triple_of(v: &View) -> [i128; 3] {
        [
            fu(v.acc_in_sign) as i128,
            fu(v.acc_in_exponent) as i128,
            fu(v.acc_in_significand) as i128,
        ]
    }

    #[test]
    fn transition_only_forgeries_are_rejected() {
        let ctxs = big_contexts();
        let mut rng = Rng(0x7272_0002);
        // name -> (tried, effective, rejected by exactly the one boundary frame, export changed)
        let mut stats: BTreeMap<&'static str, [u64; 4]> = BTreeMap::new();
        for round in 0..40_000usize {
            let ctx = ctxs[rng.below(ctxs.len() as u64) as usize];
            let rpc = ctx.rpc();
            let cell = rng.below(ctx.cells() as u64) as usize;
            let base = cell * rpc;
            let j = 1 + rng.below(rpc as u64 - 1) as usize;
            let honest_cell = ctx.honest_rows(cell);
            let src: Vec<(usize, usize)> = (0..rpc).map(|x| (cell, x)).collect();
            let kind = round % 4;
            let (name, rows): (&'static str, Vec<Row>) = match kind {
                0 | 1 => {
                    let own = triple_of(honest_cell[j].borrow());
                    let target = if kind == 0 {
                        [0, 0, 0]
                    } else {
                        let other = (cell + 1 + rng.below(ctx.cells() as u64 - 1) as usize) % ctx.cells();
                        triple_of(ctx.rows[other * rpc + j].borrow())
                    };
                    let mut ov = Ov::at(j);
                    for c in 0..3 {
                        ov.acc_in_delta[c] = target[c] - own[c];
                    }
                    (
                        if kind == 0 {
                            "accumulator restarted from +0 at row j (earlier rows dropped from the sum)"
                        } else {
                            "accumulator at row j taken from another cell"
                        },
                        witness_cell_x(ctx, cell, &src, &[ov], 0, None),
                    )
                }
                2 => {
                    // E_CELL per part: rows < j and rows >= j each use the maximum of their own part.
                    let mut rows = honest_cell.to_vec();
                    let mut prefix_skips = 0;
                    for (lo, hi) in [(0, j), (j, rpc)] {
                        let mut e_cell = 0u64;
                        let mut anchors = Vec::new();
                        for row in &rows[lo..hi] {
                            let v: &View = row.borrow();
                            for i in 0..32 {
                                e_cell = e_cell.max(fu(v.product_binades[i]));
                            }
                            for s in 0..2 {
                                if v.steps[s].sum_is_zero == F::ZERO {
                                    e_cell = e_cell.max(fu(v.steps[s].out_exponent) + 12);
                                }
                            }
                            anchors.push(core::array::from_fn(|l| fu(v.lanes[l].anchor)));
                        }
                        census_pass(&mut rows[lo..hi], e_cell, &anchors);
                        if lo == 0 {
                            let v: &View = rows[j - 1].borrow();
                            prefix_skips = fu(v.cell_skips);
                        } else {
                            for row in &mut rows[lo..hi] {
                                let v: &mut View = row.borrow_mut();
                                v.cell_skips += F::from_canonical_u64(prefix_skips);
                            }
                        }
                    }
                    ("E_CELL constant on rows < j and on rows >= j, each its own maximum", rows)
                }
                _ => {
                    let mut rows = honest_cell.to_vec();
                    let prefix = {
                        let v: &View = rows[j - 1].borrow();
                        v.cell_skips
                    };
                    for row in &mut rows[j..] {
                        let v: &mut View = row.borrow_mut();
                        v.cell_skips -= prefix;
                    }
                    ("skip count restarted at row j (earlier skips dropped)", rows)
                }
            };
            let e = stats.entry(name).or_default();
            e[0] += 1;
            if rows == honest_cell {
                continue;
            }
            e[1] += 1;
            let export_changed = exports(&rows) != exports(honest_cell);
            let (frames, row_bad) = failing_frames(ctx, &cell_map(ctx, cell, rows));
            assert!(!row_bad, "{name}: a row check fails, the forgery is not transition-only");
            assert_eq!(frames, vec![base + j - 1], "{name}: ctx '{}' cell {cell} row {j}", ctx.name);
            e[2] += 1;
            e[3] += export_changed as u64;
        }
        for (k, v) in &stats {
            println!(
                "transitions: {k:<78} tried {:>6} effective {:>6} rejected by the one frame (j-1, j) only {:>6} export would change {:>6}",
                v[0], v[1], v[2], v[3]
            );
        }
    }

    // ------------------------------------------------------------------------------------------
    // What the integrated CTL assembly registers
    // ------------------------------------------------------------------------------------------
    #[test]
    fn no_lookup_is_dropped_by_the_ctl_assembly() {
        for device in [Device::H100, Device::B200, Device::Tensix] {
            let scale = ScaleProgram::new_for_device(4, 4, 2048, 32, device);
            let tables = lut_tables(device);
            let inventories = lut_inventories::<F>(device, &scale);
            let mut total = 0usize;
            for (table, lookups) in &inventories {
                for (n, l) in lookups.iter().enumerate() {
                    assert!(
                        tables.contains(&l.table),
                        "{device:?}: lookup {n} of {table:?} targets {:?}, which has no channel: it would be dropped",
                        l.table
                    );
                }
                total += lookups.len();
            }
            let matmul = &inventories[Table::Matmul as usize].1;
            println!(
                "registration: {device:?}: {} LUT tables, {total} lookup instances registered, Matmul {}",
                tables.len(),
                matmul.len()
            );
            if device == Device::Tensix {
                // The registered inventory is the one the row checks of this file use.
                let own = matmul_tensix_lut_lookups::<F>();
                assert_eq!(matmul.len(), own.len());
                assert_eq!(matmul.len(), 154);
                for t in TENSIX_MATMUL_LUT_TABLES {
                    assert!(tables.contains(&t));
                }
                let used: BTreeSet<String> = matmul.iter().map(|l| format!("{:?}", l.table)).collect();
                let want: BTreeSet<String> = TENSIX_MATMUL_LUT_TABLES.iter().map(|t| format!("{t:?}")).collect();
                assert_eq!(used, want);
            }
            let ctls = all_cross_table_lookups::<F>(device, &scale);
            println!("registration: {device:?}: {} cross-table lookups", ctls.len());
        }
    }

    // ------------------------------------------------------------------------------------------
    // The verifier's native replay against the AIR's model and the transcription (rank 32 too)
    // ------------------------------------------------------------------------------------------
    #[test]
    fn native_replay_equals_the_air_model() {
        use crate::v4::api::utils::Tensix;
        let mut rng = Rng(0xA11CE);
        let mut checked = 0u64;
        for (k, cells) in [(32usize, 60_000usize), (64, 8_000), (128, 4_000), (1024, 200)] {
            for n in 0..cells {
                let fam = n % 12;
                let a = family_row(fam, k, 0, &mut rng);
                let b = family_row((fam + n / 12) % 12, k, 1, &mut rng);
                let native = Tensix::cell(&a, &b).unwrap();
                let air = cell_bits(&a, &b);
                let (transcription, _) = spec::cell(&a, &b);
                assert_eq!(native, air, "k {k} cell {n}");
                assert_eq!(native, transcription, "k {k} cell {n}");
                checked += 1;
            }
        }
        // The rank-32 noise path the verifier calls.
        let (m, n, r) = (16usize, 64usize, 32usize);
        let a: Vec<u8> = (0..m).flat_map(|_| family_row(1, r, 0, &mut rng)).collect();
        let b: Vec<u8> = (0..n).flat_map(|_| family_row(1, r, 1, &mut rng)).collect();
        let out = Device::Tensix.matmul_fp8_parallel(&a, &b, m, n, r).unwrap();
        for i in 0..m {
            for j in 0..n {
                assert_eq!(
                    out[i * n + j].to_bits(),
                    cell_bits(&a[i * r..(i + 1) * r], &b[j * r..(j + 1) * r])
                );
            }
        }
        // NaN codes are rejected by the native replay.
        let mut bad = vec![0x38u8; 32];
        bad[7] = 0x7F;
        assert!(Tensix::cell(&bad, &[0x38u8; 32]).is_err());
        assert!(Device::Tensix.matmul_fp8_parallel(&bad, &[0x38u8; 32], 1, 1, 32).is_err());
        println!("replay: cells compared {checked}, rank-32 outputs {}", m * n);
    }
}
