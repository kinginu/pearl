//! Plaintext tests of the Tensix device: the replay against the silicon-checked model
//! vectors, the jackpot policy against its Python port, and plain proofs end to end.

use std::collections::HashMap;

use base64::Engine;
use rand::SeedableRng;
use rand_chacha::ChaCha8Rng;
use sha2::{Digest, Sha256};

use crate::v4::api::dtype::fp8_e4m3_to_f32;
use crate::v4::api::jackpot_policy::{JackpotPolicy, OperandStrip};
use crate::v4::api::mine::mine_with_rng;
use crate::v4::api::noise::{OperandNoise, sample_line};
use crate::v4::api::prequant::{BLOCK_SIZE, exact_norms, open_prequant};
use crate::v4::api::primitives::{BlockHeader, Hash256, IncompleteBlockHeader};
use crate::v4::api::public_params::Device;
use crate::v4::api::quantization::Fp8E4M3Quant;
use crate::v4::api::utils::{TENSIX_LANE_PRODUCTS, Tensix, TensixPolicyExponents};
use crate::v4::api::verify::{verify_plain_proof, verify_plain_share};
use crate::v4::api::zk::{Fp8Job, Fp8VerifierCache, sample_dense_statement_for_device};
use crate::v4::circuit::unpredictability::{budget, grid_exponent_from_binades};

const VECTORS: &str = include_str!("../../../tests/tensix/model_vectors.txt");
const POLICY_FIXTURE: &str = include_str!("../../../tests/tensix/policy_fixture.txt");
const SENTINEL_REJECTED: u32 = 0xFFFF_FFFF;
const RANK: usize = 32;

fn hex_bytes(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn hex32(s: &str) -> u32 {
    u32::from_str_radix(s, 16).unwrap()
}

fn hex64(s: &str) -> u64 {
    u64::from_str_radix(s, 16).unwrap()
}

fn records(kind: &str) -> Vec<Vec<&'static str>> {
    VECTORS
        .lines()
        .map(|line| line.split(' ').collect::<Vec<_>>())
        .filter(|fields| fields[0] == kind)
        .collect()
}

fn is_nan_code(code: u8) -> bool {
    code & 0x7F == 0x7F
}

/// The pseudo-random stream shared with the vector and fixture generators.
struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

fn byte_uniform(x: u64) -> u8 {
    let b = (x & 0xFF) as u8;
    if is_nan_code(b) { b ^ 1 } else { b }
}

fn byte_realistic(x: u64) -> u8 {
    let e = if x % 100 < 8 { 4 } else { 9 + (x >> 8) % 6 };
    ((((x >> 19) & 1) << 7) | (e << 3) | ((x >> 16) & 7)) as u8
}

fn byte_sparse(x: u64) -> u8 {
    if x.is_multiple_of(4) {
        if (x >> 2) & 1 == 1 { 0x80 } else { 0x00 }
    } else {
        byte_uniform(x >> 8)
    }
}

fn random_step(rng: &mut SplitMix64) -> (u32, [u8; 16], [u8; 16]) {
    let r = rng.next();
    let r2 = rng.next();
    let acc = match r % 4 {
        0 | 1 => ((r2 & 0x807F_FFFF) | ((110 + ((r2 >> 23) & 0xFF) % 41) << 23)) as u32,
        2 => ((r2 & 0xFFFF_FFFF) as u32).max(1),
        _ => ((r2 & 0x807F_FFFF) | ((1 + ((r2 >> 23) & 0xFF) % 254) << 23)) as u32,
    };
    let byte: fn(u64) -> u8 = match (r >> 8) % 3 {
        0 => byte_realistic,
        1 => byte_uniform,
        _ => byte_sparse,
    };
    let mut a = [0u8; 16];
    let mut b = [0u8; 16];
    for x in a.iter_mut().chain(b.iter_mut()) {
        *x = byte(rng.next());
    }
    (acc, a, b)
}

fn fnv1a64(words: impl IntoIterator<Item = u32>) -> u64 {
    let mut h: u64 = 0xCBF2_9CE4_8422_2325;
    for word in words {
        for byte in word.to_le_bytes() {
            h ^= u64::from(byte);
            h = h.wrapping_mul(0x100_0000_01B3);
        }
    }
    h
}

fn single_product_outputs() -> Vec<u32> {
    let mut out = Vec::with_capacity(1 << 16);
    for a in 0..=u8::MAX {
        for b in 0..=u8::MAX {
            let mut a_row = [0u8; 32];
            let mut b_row = [0u8; 32];
            a_row[0] = a;
            b_row[0] = b;
            out.push(Tensix::cell(&a_row, &b_row).unwrap_or(SENTINEL_REJECTED));
        }
    }
    out
}

#[test]
fn single_products_match_digest_and_explicit_vectors() {
    let outs = single_product_outputs();
    let digest = &records("single_digest")[0];
    assert_eq!(outs.len(), digest[1].parse::<usize>().unwrap());
    assert_eq!(fnv1a64(outs.iter().copied()), hex64(digest[2]));
    let explicit = records("single");
    assert_eq!(explicit.len(), 32);
    for fields in explicit {
        let (a, b) = (hex_bytes(fields[1])[0] as usize, hex_bytes(fields[2])[0] as usize);
        assert_eq!(outs[a * 256 + b], hex32(fields[3]), "{} * {}", fields[1], fields[2]);
    }
}

/// Every product of two E4M3 values is exact in FP32, every zero product is `+0`, and
/// the NaN codes are rejected rather than given a value.
#[test]
fn single_products_are_exact() {
    let outs = single_product_outputs();
    for a in 0..=u8::MAX {
        for b in 0..=u8::MAX {
            let out = outs[a as usize * 256 + b as usize];
            if is_nan_code(a) || is_nan_code(b) {
                assert_eq!(out, SENTINEL_REJECTED);
                continue;
            }
            let exact = fp8_e4m3_to_f32(a) * fp8_e4m3_to_f32(b);
            let expected = if exact == 0.0 { 0 } else { exact.to_bits() };
            assert_eq!(out, expected, "{a:#04x} * {b:#04x}");
        }
    }
}

#[test]
fn steps_and_cells_match_model_vectors() {
    let (mut steps, mut cells) = (0, 0);
    for fields in records("step") {
        let (acc, a, b, want) = (hex32(fields[2]), hex_bytes(fields[3]), hex_bytes(fields[4]), hex32(fields[5]));
        assert_eq!(Tensix::step(acc, &a, &b).unwrap(), want, "{}", fields[1]);
        let lanes = [
            Tensix::lane(&a[..8], &b[..8]).unwrap(),
            Tensix::lane(&a[8..], &b[8..]).unwrap(),
        ];
        assert_eq!(Tensix::lane_pair_result(lanes[0], lanes[1], acc), want, "{}", fields[1]);
        steps += 1;
    }
    for fields in records("cell") {
        let (a, b, want) = (hex_bytes(fields[3]), hex_bytes(fields[4]), hex32(fields[5]));
        assert_eq!(hex32(fields[2]), 0, "cells start from +0");
        assert_eq!(Tensix::cell(&a, &b).unwrap(), want, "{}", fields[1]);
        let via_device = Device::Tensix.matmul_fp8(&a, &b, None, 1, 1, a.len()).unwrap();
        assert_eq!(via_device[0].to_bits(), want, "{}", fields[1]);
        cells += 1;
    }
    assert_eq!((steps, cells), (48, 58));
}

#[test]
fn random_steps_match_digest() {
    let fields = &records("steps_digest")[0];
    let mut rng = SplitMix64(hex64(fields[1]));
    let count: usize = fields[2].parse().unwrap();
    assert_eq!(count, 131_072);
    let outs: Vec<u32> = (0..count)
        .map(|_| {
            let (acc, a, b) = random_step(&mut rng);
            let out = Tensix::step(acc, &a, &b).unwrap();
            assert_eq!(out, Tensix::step(acc, &b, &a).unwrap(), "operand roles are interchangeable");
            out
        })
        .collect();
    assert_eq!(fnv1a64(outs), hex64(fields[3]));
}

#[test]
fn tile_matches_digest_on_every_replay_entry() {
    let fields = &records("tile_digest")[0];
    let (h, w, k): (usize, usize, usize) = (
        fields[1].parse().unwrap(),
        fields[2].parse().unwrap(),
        fields[3].parse().unwrap(),
    );
    assert_eq!((h, w, k), (16, 16, 4096));
    let codes = |seed: u64, len: usize| {
        let mut rng = SplitMix64(seed);
        (0..len).map(|_| byte_realistic(rng.next())).collect::<Vec<u8>>()
    };
    let a = codes(hex64(fields[4]), h * k);
    let b = codes(hex64(fields[5]), w * k);
    let want = hex64(fields[6]);

    let bits = |values: Vec<f32>| values.into_iter().map(f32::to_bits).collect::<Vec<u32>>();
    let tile = bits(Device::Tensix.matmul_fp8(&a, &b, None, h, w, k).unwrap());
    assert_eq!(fnv1a64(tile.iter().copied()), want);
    assert_eq!(bits(Device::Tensix.matmul_fp8_parallel(&a, &b, h, w, k).unwrap()), tile);
    let (policy_tile, exponents) = Tensix {}.matmul_fp8_policy_replay(&a, &b, h, w, k).unwrap();
    assert_eq!(bits(policy_tile), tile);
    assert_eq!(exponents.len(), h * w);
    for i in 0..h {
        for j in 0..w {
            let (a_row, b_row) = (&a[i * k..(i + 1) * k], &b[j * k..(j + 1) * k]);
            assert_eq!(Tensix::cell(a_row, b_row).unwrap(), tile[i * w + j]);
            assert_eq!(exponents[i * w + j], policy_exponents_by_definition(a_row, b_row));
        }
    }
}

/// The census inputs of one cell straight from their definition: per lane the largest
/// `E(a) + E(b)` over live products, and the cell's largest product or accumulator binade.
fn policy_exponents_by_definition(a: &[u8], b: &[u8]) -> TensixPolicyExponents {
    // `E` of DECODE: the binade of a non-zero E4M3 value.
    let exponent = |code: u8| {
        let value = fp8_e4m3_to_f32(code).abs();
        (value != 0.0).then(|| ((value.to_bits() >> 23) & 0xFF) as i32 - 127)
    };
    let binade = |value: f32| (value != 0.0).then(|| ((value.to_bits() >> 23) & 0xFF) as i32 - 127);
    let mut lane_anchors = Vec::new();
    let mut m_cell = None;
    let mut acc = 0u32;
    for (step, (a_step, b_step)) in a.chunks(16).zip(b.chunks(16)).enumerate() {
        for lane in 0..2 {
            let mut anchor = None;
            for u in 8 * lane..8 * lane + 8 {
                if let (Some(ea), Some(eb)) = (exponent(a_step[u]), exponent(b_step[u])) {
                    anchor = anchor.max(Some(ea + eb));
                    m_cell = m_cell.max(binade(fp8_e4m3_to_f32(a_step[u]) * fp8_e4m3_to_f32(b_step[u])));
                }
            }
            lane_anchors.push(anchor);
        }
        acc = Tensix::step(acc, a_step, b_step).unwrap();
        m_cell = m_cell.max(binade(f32::from_bits(acc)));
        assert_eq!(lane_anchors.len(), 2 * (step + 1));
    }
    TensixPolicyExponents { lane_anchors, m_cell }
}

#[test]
fn nan_codes_and_unsupported_shapes_are_rejected() {
    let mut a = [0x38u8; 32];
    let b = [0x38u8; 32];
    assert_eq!(Tensix::cell(&a, &b).unwrap(), 32.0f32.to_bits());
    for nan in [0x7F, 0xFF] {
        a[17] = nan;
        for (x, y) in [(&a, &b), (&b, &a)] {
            assert!(Tensix::cell(x, y).is_err());
            assert!(Tensix::step(0, &x[16..], &y[16..]).is_err());
            assert!(Tensix::lane(&x[16..24], &y[16..24]).is_err());
            assert!(Device::Tensix.matmul_fp8(x, y, None, 1, 1, 32).is_err());
            assert!(Tensix {}.matmul_fp8_policy_replay(x, y, 1, 1, 32).is_err());
        }
    }
    let a = [0x38u8; 48];
    for k in [0, 16, 48] {
        assert!(Device::Tensix.matmul_fp8(&a[..k], &a[..k], None, 1, 1, k).is_err(), "k={k}");
    }
    assert!(Device::Tensix.matmul_fp8(&a[..32], &a[..32], Some(&[0.0]), 1, 1, 32).is_err());
}

/// The lane anchor is the largest exponent sum, which sits one below the binade of a
/// product whose significands multiply past two; an empty lane has no anchor.
#[test]
fn census_anchor_is_the_exponent_sum_not_the_product_binade() {
    let mut a = [0u8; 32];
    let mut b = [0u8; 32];
    // 1.875 * 1.875 = 3.515625: exponent sum 0, magnitude binade 1.
    a[0] = 0x3F;
    b[0] = 0x3F;
    let (out, exponents) = Tensix {}.matmul_fp8_policy_replay(&a, &b, 1, 1, 32).unwrap();
    assert_eq!(out[0], 3.515625);
    assert_eq!(exponents[0].lane_anchors, vec![Some(0), None, None, None]);
    assert_eq!(exponents[0].m_cell, Some(1));
    let grid = |anchor| grid_exponent_from_binades(Device::Tensix, anchor, exponents[0].m_cell);
    assert_eq!(grid(Some(0)), 147); // max(0 - 10, 1 - 18) + 157
    assert_eq!(grid(None), 140); // the cell magnitude alone: 1 - 18 + 157
    assert_eq!(grid_exponent_from_binades(Device::Tensix, None, None), 0);

    // A lane whose products cancel keeps its anchor; the cell magnitude keeps the products.
    a[8] = 0x7E;
    b[8] = 0x7E;
    a[9] = 0xFE;
    b[9] = 0x7E;
    let (out, exponents) = Tensix {}.matmul_fp8_policy_replay(&a, &b, 1, 1, 32).unwrap();
    assert_eq!(out[0], 3.515625);
    assert_eq!(exponents[0].lane_anchors, vec![Some(0), Some(16), None, None]);
    assert_eq!(exponents[0].m_cell, Some(17));
}

#[test]
fn device_constants_follow_the_specification() {
    let tensix = Device::Tensix;
    assert_eq!(tensix as u8, 4);
    assert_eq!(tensix.lg2_delta(), 0);
    assert_eq!(tensix.delta(), 1.0);
    assert_eq!(tensix.fp8_window_bits(), 10);
    assert_eq!(tensix.liveness_code_shift(), 384);
    assert_eq!(tensix.sigma_encoding_offset(), 14);
    assert_eq!(tensix.downscale_g(), (0.105, 0.105));
    assert_eq!(
        JackpotPolicy::for_device(tensix).census_window_terms(4096),
        TENSIX_LANE_PRODUCTS
    );
    // Everything but the window and the census is Hopper's.
    let h100 = Device::H100;
    assert_eq!(tensix.lg2_delta(), h100.lg2_delta());
    assert_eq!(tensix.liveness_code_shift(), h100.liveness_code_shift());
    assert_eq!(tensix.sigma_encoding_offset(), h100.sigma_encoding_offset());
    assert_eq!(tensix.downscale_g(), h100.downscale_g());
    assert!(Device::ALL.into_iter().all(|device| Device::IMPLEMENTED.contains(&device)));
    assert!(Device::IMPLEMENTED.contains(&tensix) && !Device::ALL.contains(&tensix));
}

/// A Tensix statement derives a STARK job, but the verifier cache has no Tensix setup and
/// never compiles one: a published Tensix statement is decoded and checked, then rejected at
/// the setup lookup, before any proof bytes are read.
#[test]
fn tensix_derives_a_stark_statement_and_rejects_without_a_cached_setup() {
    let statement = sample_dense_statement_for_device(Device::Tensix).unwrap();
    let job = Fp8Job::derive(&statement, &IncompleteBlockHeader::zero()).unwrap();
    assert_eq!(job.system.device(), Device::Tensix);

    let proposed = IncompleteBlockHeader {
        prev_block: statement.ancestor_header().block_hash(),
        ..IncompleteBlockHeader::zero()
    };
    let error = Fp8VerifierCache::default()
        .verify_block(&proposed, &[], &statement.to_bytes(), &[])
        .expect_err("no cached Tensix setup");
    assert!(
        error.to_string().contains("no cached fp8 verifier setup for Tensix"),
        "{error:#}"
    );
    assert!(crate::v4::api::cpu_b::DeviceArithmetic::for_device(Device::Tensix).is_err());
    for device in Device::ALL {
        let arithmetic = crate::v4::api::cpu_b::DeviceArithmetic::for_device(device).unwrap();
        let window_bits = if device == Device::H100 { 14 } else { 26 };
        assert_eq!(
            (arithmetic.window_bits, arithmetic.strip_g),
            (window_bits, device.downscale_g())
        );
    }
}

// ---- The jackpot policy against its Python port ----

fn sha256_hex(parts: &[&[u8]]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part);
    }
    hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

fn le16(values: &[u16]) -> Vec<u8> {
    values.iter().flat_map(|value| value.to_le_bytes()).collect()
}

fn triangular(x: u64) -> i32 {
    (x & 127) as i32 + ((x >> 16) & 127) as i32 - 127
}

fn pow2_scale(exponent: i32) -> u16 {
    ((127 + exponent) << 7) as u16
}

/// Mirror of `gen_side` in the fixture generator: integer-only operand families.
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

struct PolicyCase {
    name: String,
    k: usize,
    h: usize,
    w: usize,
    a: (Vec<i8>, Vec<u16>),
    b: (Vec<i8>, Vec<u16>),
    fields: HashMap<&'static str, &'static str>,
}

impl PolicyCase {
    fn field(&self, key: &str) -> &'static str {
        self.fields.get(key).unwrap_or_else(|| panic!("{}: missing {key}", self.name))
    }

    fn u16_list(&self, key: &str) -> Vec<u16> {
        self.field(key)
            .split(',')
            .map(|x| u16::from_str_radix(x, 16).unwrap())
            .collect()
    }
}

fn policy_cases() -> Vec<PolicyCase> {
    let mut cases = Vec::new();
    let mut lines = POLICY_FIXTURE.lines().filter(|line| !line.starts_with('#'));
    while let Some(head) = lines.next() {
        let mut words = head.split(' ');
        assert_eq!(words.next(), Some("case"));
        let name = words.next().unwrap().to_string();
        let kind = words.next().unwrap();
        let args: HashMap<&str, &str> = words.map(|word| word.split_once('=').unwrap()).collect();
        let (k, h, w): (usize, usize, usize) = (
            args["k"].parse().unwrap(),
            args["h"].parse().unwrap(),
            args["w"].parse().unwrap(),
        );
        let side = |tag: &str, rows: usize| match kind {
            "gen" => gen_side(
                args[format!("fam_{tag}").as_str()],
                args[format!("seed_{tag}").as_str()].parse().unwrap(),
                rows,
                k,
            ),
            "explicit" => {
                let decode = |key: String| base64::engine::general_purpose::STANDARD.decode(args[key.as_str()]).unwrap();
                let ints = decode(format!("{tag}_ints")).into_iter().map(|x| x as i8).collect();
                let scales = decode(format!("{tag}_scales"))
                    .chunks(2)
                    .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                    .collect();
                (ints, scales)
            }
            other => panic!("unknown case kind {other}"),
        };
        let (a, b) = (side("a", h), side("b", w));
        let mut fields = HashMap::new();
        for line in lines.by_ref() {
            if line == "end" {
                break;
            }
            let (key, value) = line.split_once(' ').unwrap_or((line, ""));
            fields.insert(key, value);
        }
        cases.push(PolicyCase {
            name,
            k,
            h,
            w,
            a,
            b,
            fields,
        });
    }
    cases
}

fn noise_lines(key: &Hash256, side: u8, factor: u8, count: usize) -> Vec<u8> {
    let mut lines = vec![0u8; count * RANK];
    for (index, line) in lines.chunks_mut(RANK).enumerate() {
        sample_line(key, side, factor, index as u32, line);
    }
    lines
}

/// Rust and the Python policy port agree on every fixture case: the rebuilt operands,
/// every check's quantities, the census grids and skip count, the tile and the fold.
#[test]
fn policy_matches_python_port() {
    let policy = JackpotPolicy::for_device(Device::Tensix);
    let quant = Fp8E4M3Quant::new(Device::Tensix);
    let cases = policy_cases();
    assert!(cases.len() >= 40, "{} cases", cases.len());
    let mut verdicts: HashMap<&str, usize> = HashMap::new();
    for case in &cases {
        let name = &case.name;
        let (k, h, w) = (case.k, case.h, case.w);
        let key = |field: &str| -> Hash256 { hex_bytes(case.field(field)).try_into().unwrap() };
        let (key_a, key_b) = (key("key_a"), key("key_b"));
        let noise_a = OperandNoise {
            e: noise_lines(&key_a, 0, 0, h),
            f: noise_lines(&key_b, 0, 1, k),
        };
        let noise_b = OperandNoise {
            e: noise_lines(&key_b, 1, 0, w),
            f: noise_lines(&key_b, 1, 1, k),
        };
        let as_bytes = |ints: &[i8]| ints.iter().map(|&x| x as u8).collect::<Vec<u8>>();
        let inputs_sha = sha256_hex(&[
            &as_bytes(&case.a.0),
            &le16(&case.a.1),
            &as_bytes(&case.b.0),
            &le16(&case.b.1),
            &noise_a.e,
            &noise_a.f,
            &noise_b.e,
            &noise_b.f,
        ]);
        assert_eq!(inputs_sha, case.field("inputs_sha"), "{name}: inputs");

        let build = |tag: &str, (ints, scales): &(Vec<i8>, Vec<u16>), rows: usize, noise: &OperandNoise| {
            let clean = open_prequant(ints, scales, rows, k, BLOCK_SIZE).unwrap();
            let norms = exact_norms(ints, scales, rows, k, BLOCK_SIZE).unwrap();
            let built = quant.noisy_quantize(ints, scales, noise, &norms).unwrap();
            assert_eq!(built.alpha, case.u16_list(&format!("{tag}_alpha")), "{name}: {tag} alpha");
            assert_eq!(built.beta, case.u16_list(&format!("{tag}_beta")), "{name}: {tag} beta");
            assert_eq!(built.l2, case.u16_list(&format!("{tag}_l2")), "{name}: {tag} l2");
            assert_eq!(
                hex_bytes(case.field(&format!("{tag}_prime_head"))),
                built.noised_part[..32],
                "{name}: {tag} operand head"
            );
            assert_eq!(
                sha256_hex(&[&built.noised_part]),
                case.field(&format!("{tag}_prime_sha")),
                "{name}: {tag} operand"
            );
            OperandStrip { clean, built }
        };
        let a = build("a", &case.a, h, &noise_a);
        let b = build("b", &case.b, w, &noise_b);

        // Every check's quantities, including the checks past the first failure.
        let report = policy.diagnose(&a, &b, k).unwrap();
        assert_eq!(report.replace('\n', "|"), case.field("report"), "{name}: report");
        let first_fail = case.field("first_fail");
        assert!(
            report.starts_with(&format!("jackpot policy rejected ({first_fail})")),
            "{name}"
        );
        let skippable: u64 = case.field("skippable").parse().unwrap();
        assert!(
            report.contains(&format!("skippable={skippable} budget={}", budget(k, h, w))),
            "{name}"
        );
        assert_eq!(
            budget(k, h, w),
            case.field("budget").parse::<u64>().unwrap(),
            "{name}: budget"
        );

        // The census grids, one per lane, and the replayed tile.
        let (tile, grids) = policy.census_grids(&a, &b, k, h, w).unwrap();
        assert!(grids.iter().all(|cell| cell.len() == k / TENSIX_LANE_PRODUCTS), "{name}");
        let flat_grids: Vec<u16> = grids.iter().flatten().map(|&grid| u16::try_from(grid).unwrap()).collect();
        let grid_head: Vec<u16> = case.field("grid_head").split(',').map(|x| x.parse().unwrap()).collect();
        assert_eq!(flat_grids[..grid_head.len()], grid_head, "{name}: grid head");
        assert_eq!(sha256_hex(&[&le16(&flat_grids)]), case.field("grid_sha"), "{name}: grids");
        let tile_bits: Vec<u32> = tile.iter().map(|x| x.to_bits()).collect();
        let tile_head: Vec<u32> = case.field("tile_head").split(',').map(hex32).collect();
        assert_eq!(tile_bits[..tile_head.len()], tile_head, "{name}: tile head");
        let tile_bytes: Vec<u8> = tile_bits.iter().flat_map(|x| x.to_le_bytes()).collect();
        assert_eq!(sha256_hex(&[&tile_bytes]), case.field("tile_sha"), "{name}: tile");

        // The verdict of the verifier's entry and the lottery message.
        let message = policy.evaluate(&a, &b, k, h, w).unwrap();
        let passed = case.field("passed") == "1";
        assert_eq!(message.is_some(), passed, "{name}: verdict");
        assert_eq!(passed, first_fail == "passed", "{name}");
        if let Some(message) = message {
            assert_eq!(message.to_vec(), hex_bytes(case.field("fold")), "{name}: fold");
        }
        *verdicts.entry(first_fail).or_default() += 1;
    }
    // The fixture exercises acceptance and a rejection by each reachable check.
    for verdict in [
        "passed",
        "noise floor (B)",
        "unpredictable summands",
        "noise coverage (A)",
        "noise coverage (B)",
    ] {
        assert!(
            verdicts.contains_key(verdict),
            "no fixture case ends in {verdict}: {verdicts:?}"
        );
    }
}

// ---- Plain proofs end to end ----

/// A mined Tensix proof verifies through the common entry, and only as Tensix: the
/// device byte is bound into the noise seeds, so the other profiles replay another tile.
#[test]
fn plain_proof_verifies_only_under_the_committed_device() {
    let parent = BlockHeader::default();
    let header = IncompleteBlockHeader {
        prev_block: parent.block_hash(),
        nbits: 0x1e00ffff, // About one in 64 tickets of a 16x16x1024 tile wins.
        ..Default::default()
    };
    let mut rng = ChaCha8Rng::seed_from_u64(0x7E4);
    let proof = mine_with_rng(&header, &parent, Device::Tensix, &mut rng).unwrap();
    assert_eq!(proof.job.common.device, Device::Tensix);
    verify_plain_proof(&header, &proof, None).unwrap();

    // The wire form carries the device byte and survives a round trip.
    let restored = crate::v4::api::plain_proof::PlainProofV4::from_bytes(&proof.to_bytes().unwrap()).unwrap();
    assert_eq!(restored.job.common.device, Device::Tensix);
    verify_plain_proof(&header, &restored, None).unwrap();

    for device in Device::ALL {
        let mut switched = proof.clone();
        switched.job.common.device = device;
        assert!(
            verify_plain_proof(&header, &switched, None).is_err(),
            "{device:?} accepted a Tensix proof"
        );
    }
    // And the converse: a proof mined for another profile does not verify as Tensix.
    for device in Device::ALL {
        let mut proof = mine_with_rng(&header, &parent, device, &mut rng).unwrap();
        verify_plain_proof(&header, &proof, None).unwrap();
        proof.job.common.device = Device::Tensix;
        assert!(
            verify_plain_proof(&header, &proof, None).is_err(),
            "Tensix accepted a {device:?} proof"
        );
    }
}

/// Share validation accepts only devices with a shipped verifier setup; the library verifier
/// still accepts every implemented device's proof.
#[test]
fn plain_shares_require_a_shipped_verifier_setup() {
    let parent = BlockHeader::default();
    let header = IncompleteBlockHeader {
        prev_block: parent.block_hash(),
        nbits: 0x1e00ffff,
        ..Default::default()
    };
    let mut rng = ChaCha8Rng::seed_from_u64(0x5A4E);
    for device in Device::IMPLEMENTED {
        let proof = mine_with_rng(&header, &parent, device, &mut rng).unwrap();
        verify_plain_proof(&header, &proof, None).unwrap();
        let share = verify_plain_share(&header, &proof, None);
        if Device::ALL.contains(&device) {
            share.unwrap();
        } else {
            let error = share.expect_err("a device without a setup is not a share").to_string();
            assert_eq!(error, format!("{device:?} has no setup in the shipped verifier cache"));
        }
    }
}

// ---- The matmul AIR against the plaintext replay and census ----

/// The rebuilt operand strips of a fixture case (`policy_matches_python_port` checks them).
fn case_strips(case: &PolicyCase) -> (OperandStrip, OperandStrip) {
    let quant = Fp8E4M3Quant::new(Device::Tensix);
    let (k, h, w) = (case.k, case.h, case.w);
    let key = |field: &str| -> Hash256 { hex_bytes(case.field(field)).try_into().unwrap() };
    let (key_a, key_b) = (key("key_a"), key("key_b"));
    let noise_a = OperandNoise {
        e: noise_lines(&key_a, 0, 0, h),
        f: noise_lines(&key_b, 0, 1, k),
    };
    let noise_b = OperandNoise {
        e: noise_lines(&key_b, 1, 0, w),
        f: noise_lines(&key_b, 1, 1, k),
    };
    let build = |(ints, scales): &(Vec<i8>, Vec<u16>), rows: usize, noise: &OperandNoise| {
        let clean = open_prequant(ints, scales, rows, k, BLOCK_SIZE).unwrap();
        let norms = exact_norms(ints, scales, rows, k, BLOCK_SIZE).unwrap();
        let built = quant.noisy_quantize(ints, scales, noise, &norms).unwrap();
        OperandStrip { clean, built }
    };
    (build(&case.a, h, &noise_a), build(&case.b, w, &noise_b))
}

/// Runs both trace generators on one tile and compares every cell word, every lane grid and
/// every skip count with the plaintext replay and census. Returns the skippable total.
fn assert_air_matches_plaintext(name: &str, a: &OperandStrip, b: &OperandStrip, la: &[u64], lb: &[u64], k: usize) -> u64 {
    use core::borrow::Borrow;

    use plonky2::field::goldilocks_field::GoldilocksField as F;
    use plonky2::field::types::PrimeField64;

    use crate::v4::circuit::matmul_tensix::{MatmulStarkTensix, MatmulTensixColumnsView};
    use crate::v4::circuit::unpredictability::skip;

    let (h, w) = (a.built.noised_part.len() / k, b.built.noised_part.len() / k);
    let (codes_a, codes_b) = (&a.built.noised_part, &b.built.noised_part);
    let tile: Vec<u32> = Device::Tensix
        .matmul_fp8(codes_a, codes_b, None, h, w, k)
        .unwrap()
        .iter()
        .map(|x| x.to_bits())
        .collect();
    let (census_tile, grids) = JackpotPolicy::for_device(Device::Tensix).census_grids(a, b, k, h, w).unwrap();
    assert_eq!(tile, census_tile.iter().map(|x| x.to_bits()).collect::<Vec<_>>(), "{name}");
    let cell_skips: Vec<u64> = (0..h * w)
        .map(|cell| {
            (0..k)
                .filter(|&u| {
                    skip(
                        la[cell / w * k + u],
                        lb[cell % w * k + u],
                        grids[cell][u / TENSIX_LANE_PRODUCTS],
                    )
                })
                .count() as u64
        })
        .collect();

    let program = MatmulStarkTensix::<F, 2>::new(h, w, k);
    let rows_per_cell = program.rows_per_cell();
    let witness = program.generate_witness(codes_a, codes_b, la, lb, false);
    assert_eq!(witness.fill.cell_words, tile, "{name}: direct fill cell words");
    assert_eq!(witness.fill.census.cell_skips, cell_skips, "{name}: direct fill skips");
    for (row, lanes) in witness.fill.census.lane_grids.iter().enumerate() {
        let (cell, step) = (row / rows_per_cell, row % rows_per_cell);
        let want = &grids[cell][4 * step..4 * step + 4];
        assert_eq!(
            lanes.map(u64::from).as_slice(),
            want,
            "{name}: direct fill grids, cell {cell} row {step}"
        );
    }

    let (rows, _) = program.generate_trace(codes_a, codes_b, la, lb);
    let v = |x: F| x.to_canonical_u64();
    for (row, values) in rows[..program.live_rows()].iter().enumerate() {
        let view: &MatmulTensixColumnsView<F> = values.borrow();
        let (cell, step) = (row / rows_per_cell, row % rows_per_cell);
        for (lane, columns) in view.lanes.iter().enumerate() {
            assert_eq!(
                v(columns.grid),
                grids[cell][4 * step + lane],
                "{name}: cell {cell} row {step} lane {lane}"
            );
        }
        if step + 1 == rows_per_cell {
            let word = v(view.cell_result_f32_lo) | (v(view.cell_result_f32_hi) << 16);
            assert_eq!(word as u32, tile[cell], "{name}: cell {cell} word");
            assert_eq!(v(view.cell_skips), cell_skips[cell], "{name}: cell {cell} skips");
        }
    }
    cell_skips.iter().sum()
}

/// The AIR's witness and the plaintext verifier are independent ports of the model: on
/// every policy fixture case they agree on the tile, the lane grids and the skip census.
#[test]
fn tensix_air_matches_the_plaintext_replay_and_census_on_the_policy_fixture() {
    use crate::v4::circuit::unpredictability::lambda;

    for case in &policy_cases() {
        let (a, b) = case_strips(case);
        let lambdas = |side: &OperandStrip| -> Vec<u64> {
            side.clean
                .iter()
                .enumerate()
                .map(|(i, &x)| lambda(Device::Tensix, side.built.alpha[i / case.k], x, side.built.l2[i / case.k]))
                .collect()
        };
        let skippable = assert_air_matches_plaintext(&case.name, &a, &b, &lambdas(&a), &lambdas(&b), case.k);
        assert_eq!(skippable, case.field("skippable").parse::<u64>().unwrap(), "{}", case.name);
    }
}

/// The same agreement on raw code tiles: padded and unpadded geometries, every byte family,
/// empty lanes and all-zero cells.
#[test]
fn tensix_air_matches_the_plaintext_replay_and_census_on_code_tiles() {
    let strip = |codes: Vec<u8>| OperandStrip {
        clean: Vec::new(),
        built: crate::v4::api::quantization::BuiltRows {
            noised_part: codes,
            alpha: Vec::new(),
            beta: Vec::new(),
            l2: Vec::new(),
        },
    };
    let mut rng = SplitMix64(0x7E45_1C0D);
    let mut total = 0;
    for (h, w, k, family) in [
        (3usize, 5usize, 128usize, byte_realistic as fn(u64) -> u8),
        (2, 2, 1024, byte_uniform),
        (4, 4, 64, byte_sparse),
        (1, 1, 4096, byte_realistic),
        (5, 3, 32, byte_uniform),
        (2, 7, 2080, byte_sparse),
        (16, 16, 1024, byte_realistic),
    ] {
        let mut codes = |len: usize| -> Vec<u8> { (0..len).map(|_| family(rng.next())).collect() };
        let (mut a, mut b) = (codes(h * k), codes(w * k));
        // An all-zero cell, an empty lane and an empty step inside live cells.
        a[..k].fill(0);
        b[k / 2..k / 2 + 8].fill(0x80);
        if k >= 64 {
            b[(w - 1) * k + 16..(w - 1) * k + 32].fill(0);
        }
        let mut lambdas = |len: usize| -> Vec<u64> { (0..len).map(|_| 12_928 + rng.next() % 41_280).collect() };
        let (la, lb) = (lambdas(h * k), lambdas(w * k));
        total += assert_air_matches_plaintext(&format!("{h}x{w}x{k}"), &strip(a), &strip(b), &la, &lb, k);
    }
    assert!(total > 0, "the code tiles must exercise the skip census");
}
