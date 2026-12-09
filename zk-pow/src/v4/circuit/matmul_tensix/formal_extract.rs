//! Extraction of the Tensix AIR for formal verification (test-only).
//!
//! `eval_matmul_tensix_constraints` is generic over its evaluator, so running it over a symbolic
//! value type yields every constraint as a polynomial in the local columns, the next-row columns
//! and the public inputs. The dump lists them in emission order with their row kind, followed by
//! the lookup inventory of `ctl::matmul_tensix_lut_lookups`, the column names and the committed rows
//! of the small lookup tables. The checked-in copy is `formal_extract/tensix_air.json`; the Lean
//! definitions are generated from it.
//!
//! The extractor is cross-checked at random points against the prover's own evaluation
//! (`eval_packed_generic` through a `ConstraintConsumer`) and against starky's `Column` and
//! `Filter` evaluation.
//!
//! `TENSIX_FORMAL_OUT=<dir>` writes the dump and the point file; `TENSIX_FORMAL_SEED` and
//! `TENSIX_FORMAL_POINTS` change the points.

use std::collections::BTreeMap;

use plonky2::field::goldilocks_field::GoldilocksField;
use plonky2::field::polynomial::PolynomialValues;
use plonky2::field::types::{Field, Field64, PrimeField64};
use serde_json::{Value, json};
use starky::constraint_consumer::ConstraintConsumer;
use starky::evaluation_frame::{StarkEvaluationFrame, StarkFrame};
use starky::lookup::{Column, Filter};
use starky::stark::Stark;

use super::columns::{
    GROUP_WIDTH, HK_PUBLIC_INPUT, HW_PUBLIC_INPUT, LANES_PER_ROW, MATMUL_TENSIX_COL_MAP, NUM_LANE_ATT_LINKS,
    NUM_MATMUL_PUBLIC_INPUTS, NUM_MATMUL_TENSIX_COLUMNS, ROWS_PER_CELL_PUBLIC_INPUT, STEPS_PER_ROW, TermView, W_PUBLIC_INPUT,
};
use super::ctl::matmul_tensix_lut_lookups;
use super::stark::{MatmulStarkTensix, eval_matmul_tensix_constraints};
use super::tests::reference::SplitMix64;
use crate::v4::circuit::luts::LutTable;
use crate::v4::circuit::luts::stark::lut_precommitted_values;
use crate::v4::circuit::utils::evaluator::Evaluator;

type F = GoldilocksField;
const D: usize = 2;
const COLUMNS: usize = NUM_MATMUL_TENSIX_COLUMNS;
const PUBLIC_INPUTS: usize = NUM_MATMUL_PUBLIC_INPUTS;
const GOLDEN: &str = include_str!("formal_extract/tensix_air.json");
const DEFAULT_SEED: u64 = 0x7E45_1F0A_2026_1209;
const DEFAULT_POINTS: usize = 64;

// ==================================================================================================
// Symbolic evaluation
// ==================================================================================================

/// Variable ids: local columns, then next-row columns, then public inputs.
type Var = u16;
/// A polynomial: sorted variable lists to nonzero coefficients.
type Poly = BTreeMap<Vec<Var>, F>;

/// A handle into the extractor's arena (the evaluator's values must be `Copy`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Sym(u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    EveryRow,
    Transition,
    FirstRow,
    LastRow,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::EveryRow => "every_row",
            Kind::Transition => "transition",
            Kind::FirstRow => "first_row",
            Kind::LastRow => "last_row",
        }
    }
}

#[derive(Default)]
struct Extractor {
    arena: Vec<Poly>,
    constraints: Vec<(Kind, Poly)>,
}

impl Extractor {
    fn push(&mut self, p: Poly) -> Sym {
        self.arena.push(p);
        Sym(self.arena.len() as u32 - 1)
    }

    fn variable(&mut self, v: usize) -> Sym {
        self.push(BTreeMap::from([(vec![v as Var], F::ONE)]))
    }

    fn constant(&mut self, c: F) -> Sym {
        let mut p = Poly::new();
        if c != F::ZERO {
            p.insert(vec![], c);
        }
        self.push(p)
    }

    fn linear(&mut self, a: Sym, b: Sym, scale_b: F) -> Sym {
        let mut out = self.arena[a.0 as usize].clone();
        for (m, &c) in &self.arena[b.0 as usize] {
            let e = out.entry(m.clone()).or_insert(F::ZERO);
            *e += c * scale_b;
            if *e == F::ZERO {
                out.remove(m);
            }
        }
        self.push(out)
    }

    fn emit(&mut self, kind: Kind, v: Sym) {
        self.constraints.push((kind, self.arena[v.0 as usize].clone()));
    }
}

impl Evaluator<Sym, Sym> for Extractor {
    fn add(&mut self, a: Sym, b: Sym) -> Sym {
        self.linear(a, b, F::ONE)
    }

    fn sub(&mut self, a: Sym, b: Sym) -> Sym {
        self.linear(a, b, F::NEG_ONE)
    }

    fn mul(&mut self, a: Sym, b: Sym) -> Sym {
        let mut out = Poly::new();
        for (ma, &ca) in &self.arena[a.0 as usize] {
            for (mb, &cb) in &self.arena[b.0 as usize] {
                let mut m = [ma.as_slice(), mb.as_slice()].concat();
                m.sort_unstable();
                let e = out.entry(m.clone()).or_insert(F::ZERO);
                *e += ca * cb;
                if *e == F::ZERO {
                    out.remove(&m);
                }
            }
        }
        self.push(out)
    }

    fn i32(&mut self, s: i32) -> Sym {
        let magnitude = F::from_canonical_u32(s.unsigned_abs());
        self.constant(if s < 0 { -magnitude } else { magnitude })
    }

    fn u64(&mut self, s: u64) -> Sym {
        self.constant(F::from_canonical_u64(s))
    }

    fn scalar(&mut self, s: Sym) -> Sym {
        s
    }

    fn constraint(&mut self, c: Sym) {
        self.emit(Kind::EveryRow, c);
    }

    fn constraint_transition(&mut self, c: Sym) {
        self.emit(Kind::Transition, c);
    }

    fn constraint_first_row(&mut self, c: Sym) {
        self.emit(Kind::FirstRow, c);
    }

    fn constraint_last_row(&mut self, c: Sym) {
        self.emit(Kind::LastRow, c);
    }
}

/// Runs the AIR's constraint function over symbolic values.
fn extract_constraints() -> Vec<(Kind, Poly)> {
    let mut ex = Extractor::default();
    let lv: Vec<Sym> = (0..COLUMNS).map(|i| ex.variable(i)).collect();
    let nv: Vec<Sym> = (0..COLUMNS).map(|i| ex.variable(COLUMNS + i)).collect();
    let pis: Vec<Sym> = (0..PUBLIC_INPUTS).map(|i| ex.variable(2 * COLUMNS + i)).collect();
    let frame = StarkFrame::<Sym, Sym, COLUMNS, PUBLIC_INPUTS>::from_values(&lv, &nv, &pis);
    eval_matmul_tensix_constraints(&frame, &mut ex);
    ex.constraints
}

/// The same constraint function over field values, one value per constraint.
#[derive(Default)]
struct Recorder {
    values: Vec<(Kind, F)>,
}

impl Evaluator<F, F> for Recorder {
    fn add(&mut self, a: F, b: F) -> F {
        a + b
    }

    fn sub(&mut self, a: F, b: F) -> F {
        a - b
    }

    fn mul(&mut self, a: F, b: F) -> F {
        a * b
    }

    fn i32(&mut self, s: i32) -> F {
        let magnitude = F::from_canonical_u32(s.unsigned_abs());
        if s < 0 { -magnitude } else { magnitude }
    }

    fn u64(&mut self, s: u64) -> F {
        F::from_canonical_u64(s)
    }

    fn scalar(&mut self, s: F) -> F {
        s
    }

    fn constraint(&mut self, c: F) {
        self.values.push((Kind::EveryRow, c));
    }

    fn constraint_transition(&mut self, c: F) {
        self.values.push((Kind::Transition, c));
    }

    fn constraint_first_row(&mut self, c: F) {
        self.values.push((Kind::FirstRow, c));
    }

    fn constraint_last_row(&mut self, c: F) {
        self.values.push((Kind::LastRow, c));
    }
}

// ==================================================================================================
// Canonical dump
// ==================================================================================================

fn var_name(v: Var) -> String {
    let v = v as usize;
    if v < COLUMNS {
        format!("L{v}")
    } else if v < 2 * COLUMNS {
        format!("N{}", v - COLUMNS)
    } else {
        format!("P{}", v - 2 * COLUMNS)
    }
}

/// The representative of least absolute value, in decimal.
fn signed(c: F) -> String {
    let v = c.to_canonical_u64();
    if v > F::ORDER / 2 {
        format!("-{}", F::ORDER - v)
    } else {
        v.to_string()
    }
}

/// Terms by degree, then by variable list.
fn poly_json(p: &Poly) -> Value {
    let mut terms: Vec<(&Vec<Var>, &F)> = p.iter().collect();
    terms.sort_by(|a, b| (a.0.len(), a.0).cmp(&(b.0.len(), b.0)));
    Value::Array(
        terms
            .into_iter()
            .map(|(m, &c)| json!([signed(c), m.iter().map(|&v| var_name(v)).collect::<Vec<_>>()]))
            .collect(),
    )
}

/// A starky `Column` as a degree <= 2 polynomial (its public-input products are degree 2).
fn column_poly(col: &Column<F>) -> Poly {
    let (linear, next, pi_scaled, pi_offsets, constant) = col.parts();
    let mut p = Poly::new();
    let mut add = |m: Vec<Var>, c: F| {
        let e = p.entry(m.clone()).or_insert(F::ZERO);
        *e += c;
        if *e == F::ZERO {
            p.remove(&m);
        }
    };
    for &(c, f) in linear {
        add(vec![c as Var], f);
    }
    for &(c, f) in next {
        add(vec![(COLUMNS + c) as Var], f);
    }
    for &(c, s) in pi_scaled {
        add(vec![c as Var, (2 * COLUMNS + s) as Var], F::ONE);
    }
    for &s in pi_offsets {
        add(vec![(2 * COLUMNS + s) as Var], F::ONE);
    }
    add(vec![], constant);
    p
}

fn filter_json(filter: &Filter<F>) -> Value {
    let (products, constants) = filter.parts();
    json!({
        "products": products
            .iter()
            .map(|(a, b)| json!([poly_json(&column_poly(a)), poly_json(&column_poly(b))]))
            .collect::<Vec<_>>(),
        "sums": constants.iter().map(|c| poly_json(&column_poly(c))).collect::<Vec<_>>(),
    })
}

/// Every column's field path, built from the column map so the compiler ties name to index.
fn column_names() -> Vec<String> {
    let m = &MATMUL_TENSIX_COL_MAP;
    let mut named: Vec<(usize, String)> = Vec::new();
    let mut put = |idx: usize, name: String| named.push((idx, name));
    for (idx, name) in [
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
        put(idx, name.to_string());
    }
    for i in 0..GROUP_WIDTH {
        put(m.operand_codes_a[i], format!("operand_codes_a_{i}"));
        put(m.operand_codes_b[i], format!("operand_codes_b_{i}"));
        put(m.aligned_products[i], format!("aligned_products_{i}"));
        put(m.product_exponents[i], format!("product_exponents_{i}"));
        put(m.product_binades[i], format!("product_binades_{i}"));
        put(m.lambda_a[i], format!("lambda_a_{i}"));
        put(m.lambda_b[i], format!("lambda_b_{i}"));
        put(m.skip_flag[i], format!("skip_flag_{i}"));
    }
    let mut put_term = |prefix: String, t: &TermView<usize>| {
        for (idx, field) in [
            (t.shift_power, "shift_power"),
            (t.value_lo, "value_lo"),
            (t.value_hi, "value_hi"),
            (t.remainder_lo, "remainder_lo"),
            (t.remainder_hi, "remainder_hi"),
            (t.remainder_bound_lo, "remainder_bound_lo"),
            (t.remainder_bound_hi, "remainder_bound_hi"),
        ] {
            put(idx, format!("{prefix}_{field}"));
        }
    };
    for l in 0..LANES_PER_ROW {
        put_term(format!("lane_terms_{l}"), &m.lane_terms[l]);
    }
    for s in 0..STEPS_PER_ROW {
        put_term(format!("steps_{s}_acc_term"), &m.steps[s].acc_term);
    }
    for l in 0..LANES_PER_ROW {
        let lane = &m.lanes[l];
        put(lane.anchor, format!("lanes_{l}_anchor"));
        put(lane.live, format!("lanes_{l}_live"));
        for n in 0..NUM_LANE_ATT_LINKS {
            put(lane.attainment[n], format!("lanes_{l}_attainment_{n}"));
        }
        put(lane.grid, format!("lanes_{l}_grid"));
    }
    for s in 0..STEPS_PER_ROW {
        let st = &m.steps[s];
        for (idx, field) in [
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
            put(idx, format!("steps_{s}_{field}"));
        }
    }
    named.sort();
    let indices: Vec<usize> = named.iter().map(|(i, _)| *i).collect();
    assert_eq!(
        indices,
        (0..COLUMNS).collect::<Vec<_>>(),
        "every column is named exactly once"
    );
    named.into_iter().map(|(_, name)| name).collect()
}

fn public_input_names() -> Vec<&'static str> {
    let mut names = vec![""; PUBLIC_INPUTS];
    names[ROWS_PER_CELL_PUBLIC_INPUT] = "rows_per_cell";
    names[W_PUBLIC_INPUT] = "w";
    names[HW_PUBLIC_INPUT] = "hw";
    names[HK_PUBLIC_INPUT] = "hk";
    assert!(names.iter().all(|n| !n.is_empty()));
    names
}

/// The canonical dump: one line per constraint and per lookup, fixed key order.
fn dump() -> String {
    let constraints = extract_constraints();
    let lookups = matmul_tensix_lut_lookups::<F>();
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str("\"format\": \"tensix-air-dump-1\",\n");
    out.push_str(&format!("\"modulus\": \"{}\",\n", F::ORDER));
    out.push_str(&format!("\"columns\": {},\n", json!(column_names())));
    out.push_str(&format!("\"public_inputs\": {},\n", json!(public_input_names())));
    out.push_str("\"constraints\": [\n");
    for (i, (kind, poly)) in constraints.iter().enumerate() {
        let sep = if i + 1 == constraints.len() { "" } else { "," };
        let line = json!({"index": i, "kind": kind.name(), "terms": poly_json(poly)});
        out.push_str(&format!("{line}{sep}\n"));
    }
    out.push_str("],\n\"lookups\": [\n");
    for (i, l) in lookups.iter().enumerate() {
        let sep = if i + 1 == lookups.len() { "" } else { "," };
        let line = json!({
            "index": i,
            "table": format!("{:?}", l.table),
            "keys": l.keys.iter().map(|c| poly_json(&column_poly(c))).collect::<Vec<_>>(),
            "values": l.values.iter().map(|c| poly_json(&column_poly(c))).collect::<Vec<_>>(),
            "filter": filter_json(&l.filter),
        });
        out.push_str(&format!("{line}{sep}\n"));
    }
    out.push_str("],\n\"tables\": [\n");
    out.push_str(&table_rows_json());
    out.push_str("]\n}\n");
    out
}

/// The committed rows of the small tables the mechanised gadgets read, `[key, values...]` per row,
/// from the generator behind the setup commitment. RANGE16 is only confirmed to be the ramp.
fn table_rows_json() -> String {
    let ramp = lut_precommitted_values::<F>(LutTable::Range16);
    assert_eq!(ramp.len(), 1);
    assert!(ramp[0].iter().enumerate().all(|(i, &v)| v == F::from_canonical_usize(i)));
    let mut lines = vec![json!({"table": "Range16", "ramp_rows": ramp[0].len()}).to_string()];
    for table in [LutTable::TensixShift, LutTable::Width32] {
        let columns = lut_precommitted_values::<F>(table);
        let rows: Vec<Vec<String>> = (0..columns[0].len())
            .map(|r| columns.iter().map(|c| c[r].to_canonical_u64().to_string()).collect())
            .collect();
        lines.push(json!({"table": format!("{table:?}"), "rows": rows}).to_string());
    }
    lines.join(",\n") + "\n"
}

// ==================================================================================================
// Reading the dump back and evaluating it
// ==================================================================================================

fn parse_var(name: &str) -> usize {
    let index: usize = name[1..].parse().unwrap();
    match &name[..1] {
        "L" => index,
        "N" => COLUMNS + index,
        "P" => 2 * COLUMNS + index,
        other => panic!("unknown variable class {other}"),
    }
}

fn parse_coefficient(text: &str) -> F {
    match text.strip_prefix('-') {
        Some(magnitude) => -F::from_canonical_u64(magnitude.parse().unwrap()),
        None => F::from_canonical_u64(text.parse().unwrap()),
    }
}

/// Evaluates a dumped polynomial at `point = lv ++ nv ++ public inputs`.
fn eval_terms(terms: &Value, point: &[F]) -> F {
    terms
        .as_array()
        .unwrap()
        .iter()
        .map(|term| {
            let coefficient = parse_coefficient(term[0].as_str().unwrap());
            term[1]
                .as_array()
                .unwrap()
                .iter()
                .fold(coefficient, |acc, v| acc * point[parse_var(v.as_str().unwrap())])
        })
        .sum()
}

fn eval_filter(filter: &Value, point: &[F]) -> F {
    let products: F = filter["products"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| eval_terms(&pair[0], point) * eval_terms(&pair[1], point))
        .sum();
    let sums: F = filter["sums"].as_array().unwrap().iter().map(|c| eval_terms(c, point)).sum();
    products + sums
}

fn kind_of(name: &str) -> Kind {
    match name {
        "every_row" => Kind::EveryRow,
        "transition" => Kind::Transition,
        "first_row" => Kind::FirstRow,
        "last_row" => Kind::LastRow,
        other => panic!("unknown kind {other}"),
    }
}

fn random_field(rng: &mut SplitMix64) -> F {
    F::from_noncanonical_u64(rng.next())
}

fn seed() -> u64 {
    std::env::var("TENSIX_FORMAL_SEED").map_or(DEFAULT_SEED, |s| s.parse().unwrap())
}

fn num_points() -> usize {
    std::env::var("TENSIX_FORMAL_POINTS").map_or(DEFAULT_POINTS, |s| s.parse().unwrap())
}

fn decimal(values: &[F]) -> Vec<String> {
    values.iter().map(|v| v.to_canonical_u64().to_string()).collect()
}

/// Compares the dump `text` with the prover's evaluation at random points. Returns the point
/// file: the points with the per-constraint and per-lookup values of the real code.
fn cross_check(text: &str) -> Result<String, String> {
    let parsed: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let constraints = parsed["constraints"].as_array().unwrap();
    let lookups = parsed["lookups"].as_array().unwrap();
    let inventory = matmul_tensix_lut_lookups::<F>();
    if lookups.len() != inventory.len() {
        return Err(format!(
            "{} dumped lookups, {} in the inventory",
            lookups.len(),
            inventory.len()
        ));
    }
    let stark = MatmulStarkTensix::<F, D>::new(1, 1, GROUP_WIDTH);
    let mut rng = SplitMix64(seed());
    let mut points = Vec::new();
    for t in 0..num_points() {
        let point: Vec<F> = (0..2 * COLUMNS + PUBLIC_INPUTS).map(|_| random_field(&mut rng)).collect();
        let (lv, rest) = point.split_at(COLUMNS);
        let (nv, pis) = rest.split_at(COLUMNS);
        let [alpha, z_last, lagrange_first, lagrange_last] = core::array::from_fn(|_| random_field(&mut rng));
        let frame = StarkFrame::<F, F, COLUMNS, PUBLIC_INPUTS>::from_values(lv, nv, pis);

        // The constraint function over field values: one value per constraint.
        let mut recorder = Recorder::default();
        eval_matmul_tensix_constraints(&frame, &mut recorder);
        if recorder.values.len() != constraints.len() {
            return Err(format!(
                "{} dumped constraints, {} emitted",
                constraints.len(),
                recorder.values.len()
            ));
        }
        let mut folded = F::ZERO;
        for (i, (c, &(kind, value))) in constraints.iter().zip(&recorder.values).enumerate() {
            let dumped_kind = kind_of(c["kind"].as_str().unwrap());
            let dumped = eval_terms(&c["terms"], &point);
            if dumped_kind != kind || dumped != value {
                return Err(format!("constraint {i} differs at point {t}"));
            }
            let selector = match dumped_kind {
                Kind::EveryRow => F::ONE,
                Kind::Transition => z_last,
                Kind::FirstRow => lagrange_first,
                Kind::LastRow => lagrange_last,
            };
            folded = folded * alpha + dumped * selector;
        }

        // The prover's entry point: the dumped polynomials must fold to its accumulator.
        let mut consumer = ConstraintConsumer::<F>::new(vec![alpha], z_last, lagrange_first, lagrange_last);
        stark.eval_packed_generic(&frame, &mut consumer);
        if consumer.accumulators() != vec![folded] {
            return Err(format!("folded constraints differ from eval_packed_generic at point {t}"));
        }

        // Lookup expressions through starky's own evaluation, on a two-row table (lv, nv).
        let table: Vec<PolynomialValues<F>> = (0..COLUMNS).map(|c| PolynomialValues::new(vec![lv[c], nv[c]])).collect();
        let mut lookup_values = Vec::new();
        for (i, (dumped, real)) in lookups.iter().zip(&inventory).enumerate() {
            if dumped["table"].as_str().unwrap() != format!("{:?}", real.table) {
                return Err(format!("lookup {i} targets another table"));
            }
            let keys: Vec<F> = real.keys.iter().map(|c| c.eval_table(&table, 0, pis)).collect();
            let values: Vec<F> = real.values.iter().map(|c| c.eval_table(&table, 0, pis)).collect();
            let filter = real.filter.eval_table(&table, 0, pis);
            let eval_all = |list: &Value| -> Vec<F> { list.as_array().unwrap().iter().map(|c| eval_terms(c, &point)).collect() };
            if eval_all(&dumped["keys"]) != keys
                || eval_all(&dumped["values"]) != values
                || eval_filter(&dumped["filter"], &point) != filter
            {
                return Err(format!("lookup {i} differs at point {t}"));
            }
            lookup_values.push(json!({"keys": decimal(&keys), "values": decimal(&values), "filter": decimal(&[filter])[0]}));
        }
        let constraint_values: Vec<F> = recorder.values.iter().map(|&(_, v)| v).collect();
        points.push(json!({
            "lv": decimal(lv),
            "nv": decimal(nv),
            "pi": decimal(pis),
            "constraints": decimal(&constraint_values),
            "lookups": lookup_values,
        }));
    }
    let mut out = format!(
        "{{\n\"format\": \"tensix-air-points-1\",\n\"seed\": \"{}\",\n\"points\": [\n",
        seed()
    );
    for (i, p) in points.iter().enumerate() {
        let sep = if i + 1 == points.len() { "" } else { "," };
        out.push_str(&format!("{p}{sep}\n"));
    }
    out.push_str("]\n}\n");
    Ok(out)
}

// ==================================================================================================
// Tests
// ==================================================================================================

#[test]
fn dump_is_the_checked_in_copy() {
    let fresh = dump();
    if let Ok(dir) = std::env::var("TENSIX_FORMAL_OUT") {
        std::fs::write(format!("{dir}/tensix_air.json"), &fresh).unwrap();
    }
    assert!(
        fresh == GOLDEN,
        "the AIR changed: regenerate formal_extract/tensix_air.json and the Lean file"
    );
}

#[test]
fn dump_agrees_with_the_prover_evaluation() {
    let points = cross_check(GOLDEN).unwrap();
    if let Ok(dir) = std::env::var("TENSIX_FORMAL_OUT") {
        std::fs::write(format!("{dir}/tensix_air_points.json"), points).unwrap();
    }
}

#[test]
fn constraints_have_degree_at_most_three() {
    let constraints = extract_constraints();
    // Public inputs are constants of the instance, so only column variables count.
    let column_degree = |m: &Vec<Var>| m.iter().filter(|&&v| (v as usize) < 2 * COLUMNS).count();
    let degree = |p: &Poly| p.keys().map(column_degree).max().unwrap_or(0);
    assert!(constraints.iter().all(|(_, p)| degree(p) <= 3));
    assert!(constraints.iter().any(|(_, p)| degree(p) == 3));
}

/// Negative control: one changed coefficient, one dropped term and one changed kind are each caught.
#[test]
fn cross_check_catches_single_term_changes() {
    let parsed: Value = serde_json::from_str(GOLDEN).unwrap();
    let count = parsed["constraints"].as_array().unwrap().len();
    let mut rng = SplitMix64(seed() ^ 0x5EED);
    for trial in 0..24 {
        let mut mutated = parsed.clone();
        let index = (rng.next() % count as u64) as usize;
        let c = &mut mutated["constraints"][index];
        let terms = c["terms"].as_array_mut().unwrap();
        let which = (rng.next() % terms.len() as u64) as usize;
        match trial % 3 {
            0 => {
                let bumped = parse_coefficient(terms[which][0].as_str().unwrap()) + F::ONE;
                terms[which][0] = json!(signed(bumped));
            }
            1 => {
                terms.remove(which);
            }
            _ => c["kind"] = json!(if c["kind"] == "first_row" { "every_row" } else { "first_row" }),
        }
        let result = cross_check(&mutated.to_string());
        assert!(result.is_err(), "mutation {trial} of constraint {index} went unnoticed");
    }
    // A lookup key with one changed coefficient.
    let mut mutated = parsed.clone();
    mutated["lookups"][36]["keys"][0][0][0] = json!("2");
    assert!(cross_check(&mutated.to_string()).is_err());
}
