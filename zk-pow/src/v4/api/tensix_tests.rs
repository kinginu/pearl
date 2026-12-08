//! Plaintext tests of the Tensix device: the replay against the silicon-checked model
//! vectors, the jackpot policy against its Python port, and plain proofs end to end.

use crate::v4::api::dtype::fp8_e4m3_to_f32;
use crate::v4::api::jackpot_policy::JackpotPolicy;
use crate::v4::api::primitives::IncompleteBlockHeader;
use crate::v4::api::public_params::Device;
use crate::v4::api::utils::{TENSIX_LANE_PRODUCTS, Tensix, TensixPolicyExponents};
use crate::v4::api::zk::{Fp8Job, Fp8Prover, sample_dense_statement_for_device};
use crate::v4::circuit::unpredictability::grid_exponent_from_binades;

const VECTORS: &str = include_str!("../../../tests/tensix/model_vectors.txt");
const SENTINEL_REJECTED: u32 = 0xFFFF_FFFF;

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
    assert!(!tensix.has_stark_backend());
    assert!(Device::ALL.into_iter().all(Device::has_stark_backend));
    assert!(Device::ALL.into_iter().all(|device| Device::ALL_PLAIN.contains(&device)));
    assert!(Device::ALL_PLAIN.contains(&tensix) && !Device::ALL.contains(&tensix));
}

/// The STARK side has no Tensix arm: every entry fails with an error before circuit code.
#[test]
fn zero_knowledge_entries_reject_tensix_cleanly() {
    let statement = sample_dense_statement_for_device(Device::Tensix).unwrap();
    let error = Fp8Job::derive(&statement, &IncompleteBlockHeader::zero())
        .err()
        .expect("no backend");
    assert!(
        error.to_string().contains("cannot be proven or verified in zero knowledge"),
        "{error}"
    );
    assert!(Fp8Prover::setup(Device::Tensix).is_err());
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
