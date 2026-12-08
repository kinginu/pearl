//! Statement-level randomised tests of the Tensix device: plain-proof verdicts on fresh jobs
//! against the Python policy port (`tests/tensix/fuzz_statement_fixture.txt`), and device
//! relabelling of mined plain proofs.
//!
//! Regenerating the fixture: run `emit_statement_fuzz_specs` with `TENSIX_FUZZ_SPECS=<file>`,
//! then `tests/tensix/eval_statement_fuzz.py <pip dir> <file> tests/tensix/fuzz_statement_fixture.txt`.

use std::collections::BTreeMap;
use std::time::Instant;

use pearl_blake3::MerkleTree;
use plonky2_maybe_rayon::rayon::prelude::*;
use primitive_types::U256;
use sha2::{Digest, Sha256};

use crate::v2::ffi::plain_proof::MatrixMerkleProof;
use crate::v4::api::jackpot_policy::{JackpotPolicy, OperandStrip};
use crate::v4::api::layout::lane_assignment;
use crate::v4::api::noise::{OperandNoise, compute_fp8_noise};
use crate::v4::api::plain_proof::PlainProofV4;
use crate::v4::api::prequant::{BLOCK_SIZE, PrequantOperand, exact_norms, open_prequant};
use crate::v4::api::primitives::{Hash256, IncompleteBlockHeader, Sides};
use crate::v4::api::proof_utils::nbits_to_difficulty;
use crate::v4::api::public_params::test_fixtures::ancestry;
use crate::v4::api::public_params::{CommonParams, Device, HashId, JobParams, OperandParams, PublicParams, Quant};
use crate::v4::api::quantization::Fp8E4M3Quant;
use crate::v4::api::transcript::{compute_jackpot_ticket, key_a, key_b};
use crate::v4::api::utils::xor_fold_extract;
use crate::v4::api::verify::{diagnose_jackpot_policy, verify_plain_proof};

pub(crate) const FIXTURE: &str = include_str!("../../../tests/tensix/fuzz_statement_fixture.txt");
/// The golden port's success message (`golden_v4.OK_MSG`).
const GOLDEN_OK: &str = "Mining solution verified successfully";

pub(crate) struct SplitMix64(pub u64);

impl SplitMix64 {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn triangular(x: u64) -> i32 {
    (x & 127) as i32 + ((x >> 16) & 127) as i32 - 127
}

fn pow2_scale(exponent: i32) -> u16 {
    ((127 + exponent) << 7) as u16
}

/// Mirror of `gen_side` in `tests/tensix/gen_policy_fixture.py` (and `tensix_tests`).
fn gen_side(family: &str, seed: u64, rows: usize, k: usize) -> (Vec<i8>, Vec<u16>) {
    let mut rng = SplitMix64(seed);
    let n = rows * k;
    let mut scales = vec![0x3F80u16; n / BLOCK_SIZE];
    let mut ints: Vec<i32> = match family {
        "zero" => vec![0; n],
        "tri" | "scalespread" | "blockheavy" => (0..n).map(|_| triangular(rng.next())).collect(),
        "uniform" => (0..n).map(|_| (rng.next() % 255) as i32 - 127).collect(),
        "sparse75" => (0..n)
            .map(|_| {
                let x = rng.next();
                if (x >> 40) & 3 == 0 { triangular(x) } else { 0 }
            })
            .collect(),
        "flat" => (0..n).map(|_| if rng.next() & 1 == 1 { 96 } else { -96 }).collect(),
        "flatspike" => (0..n).map(|_| if rng.next() & 1 == 1 { 92 } else { -92 }).collect(),
        "lanespike" => (0..n).map(|_| triangular(rng.next()) >> 3).collect(),
        "anchor" => (0..n).map(|_| triangular(rng.next()) >> 3).collect(),
        "spike" => (0..n).map(|_| triangular(rng.next()) >> 5).collect(),
        other => panic!("unknown family {other}"),
    };
    match family {
        "lanespike" => ints.iter_mut().step_by(8).for_each(|x| *x = 127),
        "scalespread" => scales.iter_mut().for_each(|s| *s = pow2_scale((rng.next() % 9) as i32 - 4)),
        "blockheavy" => scales.iter_mut().for_each(|s| {
            let x = rng.next();
            *s = pow2_scale(((x >> 8) % 7) as i32 - 3) | (x & 0x7F) as u16;
        }),
        "anchor" | "spike" | "flatspike" => {
            let exponent = match family {
                "anchor" => 3,
                "spike" => 5,
                _ => 2,
            };
            for row in 0..rows {
                if family == "flatspike" {
                    ints[row * k..row * k + BLOCK_SIZE].iter_mut().for_each(|x| *x /= 4);
                }
                ints[row * k] = 127;
                scales[row * (k / BLOCK_SIZE)] = pow2_scale(exponent);
            }
        }
        _ => {}
    }
    (ints.into_iter().map(|x| i8::try_from(x).unwrap()).collect(), scales)
}

/// Families weighted so that roughly half the jobs pass the policy.
const FAMILY_DRAW: [&str; 16] = [
    "tri",
    "tri",
    "tri",
    "tri",
    "tri",
    "uniform",
    "zero",
    "sparse75",
    "flat",
    "flatspike",
    "lanespike",
    "scalespread",
    "blockheavy",
    "anchor",
    "spike",
    "tri",
];
const SHAPES: [(usize, usize); 9] = [
    (4, 64),
    (8, 32),
    (16, 16),
    (16, 32),
    (32, 16),
    (4, 128),
    (8, 64),
    (64, 16),
    (16, 20),
];

/// One random dense job: geometry, opened tile position, operand families and header fields.
#[derive(Clone, Debug)]
pub(crate) struct Spec {
    pub(crate) index: usize,
    pub(crate) device: Device,
    pub(crate) k: usize,
    pub(crate) m: usize,
    pub(crate) n: usize,
    pub(crate) h: usize,
    pub(crate) w: usize,
    pub(crate) ta: usize,
    pub(crate) tb: usize,
    pub(crate) fam_a: &'static str,
    pub(crate) fam_b: &'static str,
    pub(crate) seed_a: u64,
    pub(crate) seed_b: u64,
    pub(crate) root: Hash256,
    pub(crate) nbits: u32,
}

/// Compact `nbits` for the target `2^t`.
pub(crate) fn nbits_for_power(t: u32) -> u32 {
    assert!((15..=246).contains(&t));
    let r = (t - 15) % 8;
    let exponent = (t - 15 - r) / 8 + 3;
    let nbits = (exponent << 24) | (1 << (15 + r));
    assert_eq!(nbits_to_difficulty(nbits), U256::one() << t);
    nbits
}

pub(crate) fn statement_spec(index: usize) -> Spec {
    let mut rng = SplitMix64(0x7E45_57A7_0000 + index as u64);
    let (h, w) = SHAPES[rng.below(SHAPES.len() as u64) as usize];
    let k = if rng.below(4) == 0 {
        [1024, 2048, 4096][rng.below(3) as usize]
    } else {
        32 * (32 + rng.below(97) as usize)
    };
    let (m, n) = (h * (1 + rng.below(3) as usize), w * (1 + rng.below(3) as usize));
    let (ta, tb) = (h * rng.below((m / h) as u64) as usize, w * rng.below((n / w) as u64) as usize);
    let fam_a = FAMILY_DRAW[rng.below(16) as usize];
    let fam_b = FAMILY_DRAW[rng.below(16) as usize];
    let mut root = [0u8; 32];
    root.iter_mut().for_each(|x| *x = rng.next() as u8);
    // A ticket meets the target with probability between 1/4 and 1/2.
    let hwk = (h * w * k) as u64;
    let nbits = nbits_for_power(255 - (64 - hwk.leading_zeros()));
    Spec {
        index,
        device: Device::Tensix,
        k,
        m,
        n,
        h,
        w,
        ta,
        tb,
        fam_a,
        fam_b,
        seed_a: 0x5EED_0000 + 2 * index as u64,
        seed_b: 0x5EED_0000 + 2 * index as u64 + 1,
        root,
        nbits,
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn plane_proof(rows: &[Vec<u8>], opened: &[usize], key: Hash256) -> MatrixMerkleProof {
    let hash_id = HashId::Blake3Chunk1024;
    let flat: Vec<u8> = rows.concat();
    let chunk_len = hash_id.chunk_len();
    let tree = MerkleTree::with_chunk_len(&hash_id.pad(&flat), key, chunk_len).unwrap();
    let leaves = MerkleTree::compute_leaf_indices_from_rows(opened, (rows.len(), rows[0].len()), chunk_len).unwrap();
    MatrixMerkleProof {
        proof: tree.get_multileaf_proof(&leaves),
        row_indices: opened.to_vec(),
    }
}

/// The committed planes of one side: int8 value rows and little-endian BF16 scale rows.
pub(crate) struct Planes {
    values: Vec<Vec<u8>>,
    scales: Vec<Vec<u8>>,
}

fn planes(family: &str, seed: u64, rows: usize, k: usize) -> Planes {
    let (ints, scales) = gen_side(family, seed, rows, k);
    Planes {
        values: ints.chunks(k).map(|r| r.iter().map(|&x| x as u8).collect()).collect(),
        scales: scales
            .chunks(k / BLOCK_SIZE)
            .map(|r| r.iter().flat_map(|s| s.to_le_bytes()).collect())
            .collect(),
    }
}

/// The header pair of a spec: the proposed header and `σ_d`.
pub(crate) fn spec_headers(
    spec: &Spec,
) -> (
    IncompleteBlockHeader,
    Vec<crate::v4::api::primitives::BlockHeader>,
    crate::v4::api::primitives::BlockHeader,
) {
    let (proposed, chain, ancestor) = ancestry(2);
    let header = IncompleteBlockHeader {
        merkle_root: spec.root,
        nbits: spec.nbits,
        ..proposed
    };
    (header, chain, ancestor)
}

/// The plain proof of `spec` over the given committed planes.
fn plain_proof_from_planes(spec: &Spec, a: &Planes, b: &Planes) -> (IncompleteBlockHeader, PlainProofV4) {
    let (header, chain, ancestor) = spec_headers(spec);
    let keys = Sides {
        a: key_a(&header),
        b: key_b(&ancestor),
    };
    let rows_a: Vec<usize> = (spec.ta..spec.ta + spec.h).collect();
    let rows_b: Vec<usize> = (spec.tb..spec.tb + spec.w).collect();
    let operand = |rows: usize, tile: usize| OperandParams {
        num_rows: rows as u32,
        hash_id: HashId::Blake3Chunk1024,
        tile_size: tile as u32,
    };
    let proof = PlainProofV4 {
        job: JobParams {
            ancestor_header: ancestor,
            common: CommonParams {
                k: spec.k as u32,
                r: 32,
                quant: Quant::Fp8E4M3Prequant,
                device: spec.device,
            },
            operands: Sides {
                a: operand(spec.m, spec.h),
                b: operand(spec.n, spec.w),
            },
            moe: None,
        },
        ancestor_chain: chain,
        values: Sides {
            a: plane_proof(&a.values, &rows_a, keys.a),
            b: plane_proof(&b.values, &rows_b, keys.b),
        },
        scales: Sides {
            a: plane_proof(&a.scales, &rows_a, keys.a),
            b: plane_proof(&b.scales, &rows_b, keys.b),
        },
        moe_witness: None,
    };
    (header, proof)
}

pub(crate) fn build_job(spec: &Spec) -> (IncompleteBlockHeader, PlainProofV4) {
    let a = planes(spec.fam_a, spec.seed_a, spec.m, spec.k);
    let b = planes(spec.fam_b, spec.seed_b, spec.n, spec.k);
    plain_proof_from_planes(spec, &a, &b)
}

pub(crate) fn spec_line(spec: &Spec) -> String {
    let (header, _, ancestor) = spec_headers(spec);
    format!(
        "case {} k={} m={} n={} h={} w={} ta={} tb={} fam_a={} fam_b={} seed_a={} seed_b={} header={} parent={}",
        spec.index,
        spec.k,
        spec.m,
        spec.n,
        spec.h,
        spec.w,
        spec.ta,
        spec.tb,
        spec.fam_a,
        spec.fam_b,
        spec.seed_a,
        spec.seed_b,
        hex(&header.to_bytes()),
        hex(&ancestor.to_bytes())
    )
}

/// The verifier's opened and noised operand strips, rebuilt outside `verify` (its helper is private).
fn open_side(operand: &PrequantOperand, k: usize, noise: &OperandNoise, quant: &Fp8E4M3Quant) -> OperandStrip {
    let ints: Vec<i8> = operand.values.as_bytes().iter().map(|&b| b as i8).collect();
    let scales: Vec<u16> = operand
        .scales
        .as_bytes()
        .chunks(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let rows = operand.num_rows().unwrap();
    let clean = open_prequant(&ints, &scales, rows, k, BLOCK_SIZE).unwrap();
    let norms = exact_norms(&ints, &scales, rows, k, BLOCK_SIZE).unwrap();
    let built = quant.noisy_quantize(&ints, &scales, noise, &norms).unwrap();
    OperandStrip { clean, built }
}

pub(crate) fn policy_inputs(header: &IncompleteBlockHeader, plain: &PlainProofV4) -> (PublicParams, OperandStrip, OperandStrip) {
    let (private, public) = plain.parse_proof(header).expect("the job parses");
    let quant = Fp8E4M3Quant::new(public.common().device);
    let k = public.common_dim() as usize;
    let noise = compute_fp8_noise(&public, header);
    let a = open_side(&private.operands.a, k, &noise.a, &quant);
    let b = open_side(&private.operands.b, k, &noise.b, &quant);
    (public, a, b)
}

/// The plaintext jackpot ticket of an admissible job, `None` when the policy rejects it.
pub(crate) fn plaintext_ticket(header: &IncompleteBlockHeader, plain: &PlainProofV4) -> Option<Hash256> {
    let (public, a, b) = policy_inputs(header, plain);
    let k = public.common_dim() as usize;
    let message = JackpotPolicy::for_device(public.common().device)
        .evaluate(&a, &b, k, public.h() as usize, public.w() as usize)
        .unwrap()?;
    Some(compute_jackpot_ticket(&public.noise_seeds(header).a, &message).jackpot)
}

/// The ticket the job would draw if admitted: the replayed tile folded and hashed, no policy.
/// The B strip depends on the B-side seed only, so it is reused while that seed is unchanged.
fn grinding_ticket(header: &IncompleteBlockHeader, plain: &PlainProofV4, cache: &mut Option<(Hash256, OperandStrip)>) -> Hash256 {
    let (private, public) = plain.parse_proof(header).expect("the job parses");
    let device = public.common().device;
    let quant = Fp8E4M3Quant::new(device);
    let (h, w, k) = (public.h() as usize, public.w() as usize, public.common_dim() as usize);
    let seeds = public.noise_seeds(header);
    let noise = compute_fp8_noise(&public, header);
    let a = open_side(&private.operands.a, k, &noise.a, &quant);
    if cache.as_ref().is_none_or(|(seed_b, _)| *seed_b != seeds.b) {
        *cache = Some((seeds.b, open_side(&private.operands.b, k, &noise.b, &quant)));
    }
    let b = &cache.as_ref().unwrap().1;
    let tile = device
        .matmul_fp8(&a.built.noised_part, &b.built.noised_part, None, h, w, k)
        .unwrap();
    let message = xor_fold_extract(&tile, &lane_assignment(h, w));
    compute_jackpot_ticket(&seeds.a, &message).jackpot
}

// ==================================================================================================
// Statement-level agreement with the Python port
// ==================================================================================================

/// One fixture case: the spec line and the Python port's results.
pub(crate) struct FixtureCase {
    pub(crate) index: usize,
    pub(crate) spec: String,
    pub(crate) fields: BTreeMap<&'static str, &'static str>,
}

pub(crate) fn fixture_cases() -> Vec<FixtureCase> {
    let mut out = Vec::new();
    let mut lines = FIXTURE.lines().filter(|l| !l.starts_with('#'));
    while let Some(head) = lines.next() {
        let index = head.split(' ').nth(1).unwrap().parse().unwrap();
        let mut fields = BTreeMap::new();
        for line in lines.by_ref() {
            if line == "end" {
                break;
            }
            let (key, value) = line.split_once(' ').unwrap_or((line, ""));
            fields.insert(key, value);
        }
        out.push(FixtureCase {
            index,
            spec: head.to_string(),
            fields,
        });
    }
    out
}

fn sha256_hex(parts: &[&[u8]]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part);
    }
    hex(&hasher.finalize())
}

/// Rebuilds every fixture case in Rust and compares verdict, failure reason, the full policy
/// report and the ticket with the Python port's.
fn check_statement_cases(limit: usize) -> BTreeMap<String, usize> {
    let cases = fixture_cases();
    assert!(cases.len() >= 300, "the fixture holds {} cases", cases.len());
    let start = Instant::now();
    let tallies: Vec<String> = cases[..limit.min(cases.len())]
        .par_iter()
        .map(|case| {
            let spec = statement_spec(case.index);
            assert_eq!(spec_line(&spec), case.spec, "case {}: the spec generator drifted", case.index);
            let (header, plain) = build_job(&spec);
            let name = format!(
                "case {} ({}x{}x{}, {}/{})",
                case.index, spec.h, spec.w, spec.k, spec.fam_a, spec.fam_b
            );

            // The opened tile the Python port rebuilt from the same planes.
            let (a, b) = (
                planes(spec.fam_a, spec.seed_a, spec.m, spec.k),
                planes(spec.fam_b, spec.seed_b, spec.n, spec.k),
            );
            let tile_sha = sha256_hex(&[
                &a.values[spec.ta..spec.ta + spec.h].concat(),
                &a.scales[spec.ta..spec.ta + spec.h].concat(),
                &b.values[spec.tb..spec.tb + spec.w].concat(),
                &b.scales[spec.tb..spec.tb + spec.w].concat(),
            ]);
            assert_eq!(tile_sha, case.fields["tile_inputs_sha"], "{name}: opened tile");

            let verdict = match verify_plain_proof(&header, &plain, None) {
                Ok(()) => GOLDEN_OK.to_string(),
                Err(e) => e.to_string(),
            };
            assert_eq!(verdict, case.fields["msg"], "{name}: verdict");
            assert_eq!(verdict == GOLDEN_OK, case.fields["ok"] == "1", "{name}");
            let report = diagnose_jackpot_policy(&header, &plain).unwrap();
            assert_eq!(report.replace('\n', "|"), case.fields["report"], "{name}: policy report");
            let ticket = plaintext_ticket(&header, &plain);
            assert_eq!(
                ticket.map(|t| hex(&t)).unwrap_or_else(|| "-".to_string()),
                case.fields["jackpot"],
                "{name}: jackpot ticket"
            );
            let first_fail = case.fields["first_fail"];
            if verdict == GOLDEN_OK {
                "accepted".to_string()
            } else if first_fail == "passed" {
                "rejected: difficulty".to_string()
            } else {
                format!("rejected: {first_fail}")
            }
        })
        .collect();
    let mut tally = BTreeMap::new();
    for t in tallies {
        *tally.entry(t).or_default() += 1;
    }
    println!(
        "statement fuzz: {} cases in {:.1}s: {tally:?}",
        limit.min(cases.len()),
        start.elapsed().as_secs_f64()
    );
    tally
}

#[test]
fn statement_verdicts_match_python_port_quick() {
    let tally = check_statement_cases(48);
    assert!(tally.contains_key("accepted"), "{tally:?}");
}

#[test]
#[ignore = "large size: every fixture case"]
fn statement_verdicts_match_python_port_large() {
    let tally = check_statement_cases(usize::MAX);
    for verdict in [
        "accepted",
        "rejected: difficulty",
        "rejected: unpredictable summands",
        "rejected: noise floor (B)",
    ] {
        assert!(tally.contains_key(verdict), "no case ends in {verdict}: {tally:?}");
    }
}

/// Writes the spec lines the Python evaluator consumes (`TENSIX_FUZZ_SPECS`, `TENSIX_FUZZ_CASES`).
#[test]
#[ignore = "fixture generation"]
fn emit_statement_fuzz_specs() {
    let path = std::env::var("TENSIX_FUZZ_SPECS").expect("TENSIX_FUZZ_SPECS");
    let count: usize = std::env::var("TENSIX_FUZZ_CASES").map_or(330, |v| v.parse().unwrap());
    let lines: Vec<String> = (0..count).map(|i| spec_line(&statement_spec(i))).collect();
    std::fs::write(&path, lines.join("\n") + "\n").unwrap();
}

// ==================================================================================================
// Device relabelling
// ==================================================================================================

/// The relabelling target: a ticket meets it with probability `2^-grind_bits`.
fn relabel_nbits(h: usize, w: usize, k: usize, grind_bits: u32) -> u32 {
    let hwk = (h * w * k) as u64;
    assert!(hwk.is_power_of_two());
    nbits_for_power(256 - grind_bits - hwk.trailing_zeros())
}

/// Grinds the proposed header's merkle root until the job's ticket meets the target and the
/// policy admits it; returns the winning job and the number of attempts.
fn mine_original(device: Device, seed: u64, grind_bits: u32) -> (Spec, IncompleteBlockHeader, PlainProofV4, u64) {
    let (h, w, k) = (4, 64, 1024);
    let base = Spec {
        index: seed as usize,
        device,
        k,
        h,
        w,
        m: 2 * h,
        n: 2 * w,
        ta: h * (seed % 2) as usize,
        tb: w * ((seed >> 1) % 2) as usize,
        fam_a: "tri",
        fam_b: "tri",
        seed_a: 0xAB00_0000 + 2 * seed,
        seed_b: 0xAB00_0000 + 2 * seed + 1,
        root: [0; 32],
        nbits: relabel_nbits(h, w, k, grind_bits),
    };
    let bound = nbits_to_difficulty(base.nbits) * U256::from((h * w * k) as u64);
    let a = planes(base.fam_a, base.seed_a, base.m, k);
    let b = planes(base.fam_b, base.seed_b, base.n, k);
    let mut rng = SplitMix64(seed ^ 0x6A7D);
    let mut attempts = 0u64;
    let mut cache = None;
    loop {
        let mut spec = base.clone();
        spec.root.iter_mut().for_each(|x| *x = rng.next() as u8);
        attempts += 1;
        let (header, plain) = plain_proof_from_planes(&spec, &a, &b);
        if U256::from_little_endian(&grinding_ticket(&header, &plain, &mut cache)) <= bound
            && verify_plain_proof(&header, &plain, None).is_ok()
        {
            return (spec, header, plain, attempts);
        }
    }
}

#[derive(Default, Debug)]
struct RelabelTally {
    originals: BTreeMap<String, usize>,
    attempts: u64,
    rejected: BTreeMap<String, usize>,
}

fn run_relabel(per_device: &[(Device, usize)], grind_bits: u32, seed: u64) -> RelabelTally {
    let start = Instant::now();
    let jobs: Vec<(Device, u64)> = per_device
        .iter()
        .flat_map(|&(device, count)| (0..count as u64).map(move |i| (device, seed + 1000 * device as u64 + i)))
        .collect();
    type Outcome = (Device, u64, Vec<(Device, String)>);
    let results: Vec<Outcome> = jobs
        .par_iter()
        .map(|&(device, job_seed)| {
            let (_, header, plain, attempts) = mine_original(device, job_seed, grind_bits);
            let ticket = plaintext_ticket(&header, &plain).expect("the original is admissible");
            let others: Vec<Device> = if device == Device::Tensix {
                Device::ALL.to_vec()
            } else {
                vec![Device::Tensix]
            };
            let mut outcomes = Vec::new();
            for other in others {
                let mut relabelled = plain.clone();
                relabelled.job.common.device = other;
                let verdict = verify_plain_proof(&header, &relabelled, None);
                assert!(
                    verdict.is_err(),
                    "a {device:?} proof (seed {job_seed}) verified relabelled as {other:?}"
                );
                // The relabelled statement draws its own ticket; equality would bypass the lottery.
                if let Some(other_ticket) = plaintext_ticket(&header, &relabelled) {
                    assert_ne!(other_ticket, ticket, "seed {job_seed}: relabelled ticket equals the original");
                }
                outcomes.push((other, verdict.unwrap_err().to_string()));
            }
            (device, attempts, outcomes)
        })
        .collect();
    let mut tally = RelabelTally::default();
    for (device, attempts, outcomes) in results {
        *tally.originals.entry(format!("{device:?}")).or_default() += 1;
        tally.attempts += attempts;
        for (other, reason) in outcomes {
            *tally
                .rejected
                .entry(format!("{device:?} as {other:?}: {reason}"))
                .or_default() += 1;
        }
    }
    let relabels: usize = tally.rejected.values().sum();
    println!(
        "relabel: {:?} originals, {} grinding attempts, {relabels} relabelled proofs rejected in {:.1}s; per relabel a lucky pass has probability 2^-{grind_bits}, union bound {:.3e}",
        tally.originals,
        tally.attempts,
        start.elapsed().as_secs_f64(),
        relabels as f64 * 2f64.powi(-(grind_bits as i32))
    );
    for (reason, count) in &tally.rejected {
        println!("  {count:4}  {reason}");
    }
    tally
}

#[test]
fn relabelled_proofs_are_rejected_quick() {
    let tally = run_relabel(&[(Device::Tensix, 3), (Device::H100, 1), (Device::B200, 1)], 6, 0x7E1A);
    assert_eq!(tally.rejected.values().sum::<usize>(), 8);
}

#[test]
#[ignore = "large size: 200 mined proofs"]
fn relabelled_proofs_are_rejected_large() {
    let bits: u32 = std::env::var("TENSIX_RELABEL_BITS").map_or(14, |v| v.parse().unwrap());
    let tally = run_relabel(
        &[(Device::Tensix, 100), (Device::H100, 50), (Device::B200, 50)],
        bits,
        0x7E1B_0000,
    );
    assert_eq!(tally.originals.values().sum::<usize>(), 200);
}

/// Spec lines and the inputs they encode, for the record.
#[test]
fn statement_specs_are_valid_jobs() {
    for index in 0..64 {
        let spec = statement_spec(index);
        let (header, plain) = build_job(&spec);
        let (_, public) = plain.parse_proof(&header).expect("spec parses");
        assert_eq!(
            (public.h() as usize, public.w() as usize, public.common_dim() as usize),
            (spec.h, spec.w, spec.k)
        );
        assert_eq!(public.a_rows_indices()[0] as usize, spec.ta);
        assert_eq!(public.b_rows_indices()[0] as usize, spec.tb);
        assert_eq!(unhex(&hex(&header.to_bytes())), header.to_bytes());
    }
}
