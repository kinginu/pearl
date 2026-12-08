//! Batch STARK proofs of accepted jobs from the Tensix statement fuzz fixture: every proof
//! verifies, and its proven jackpot digest (a hash of the folded cell results) equals the
//! plaintext replay's ticket and the Python port's.

use std::time::Instant;

use super::super::*;
use crate::v4::api::tensix_fuzz_tests::{FixtureCase, build_job, fixture_cases, plaintext_ticket, statement_spec};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn prove_cases(cases: &[&FixtureCase]) {
    let mut timing = TimingTree::default();
    let setup = Fp8ProverSetup::build(Device::Tensix, &mut timing).expect("Tensix prover setup");
    for case in cases {
        let spec = statement_spec(case.index);
        let (header, plain) = build_job(&spec);
        let name = format!(
            "case {} ({}x{}x{}, {}/{})",
            case.index, spec.h, spec.w, spec.k, spec.fam_a, spec.fam_b
        );
        let start = Instant::now();
        let (public, proof) = zk_prove_plain_proof_fp8(&header, &plain, &setup, &mut timing)
            .unwrap_or_else(|e| panic!("{name}: proving failed: {e:#}"));
        let prove_s = start.elapsed().as_secs_f64();
        verify_fp8_block(&public, &header, &proof, &setup, None).unwrap_or_else(|e| panic!("{name}: verification failed: {e:#}"));
        let plaintext = plaintext_ticket(&header, &plain).expect("an accepted case is admissible");
        assert_eq!(public.hash_jackpot(), plaintext, "{name}: proven ticket vs plaintext");
        assert_eq!(
            hex(&public.hash_jackpot()),
            case.fields["jackpot"],
            "{name}: proven ticket vs Python"
        );
        println!("proved {name} in {prove_s:.1}s, verified; ticket {}", hex(&plaintext));
    }
}

fn accepted() -> Vec<FixtureCase> {
    fixture_cases().into_iter().filter(|c| c.fields["ok"] == "1").collect()
}

#[test]
fn tensix_fuzz_accepted_job_proves_quick() {
    let cases = accepted();
    let smallest = cases
        .iter()
        .min_by_key(|c| {
            let s = statement_spec(c.index);
            s.h * s.w * s.k
        })
        .unwrap();
    prove_cases(&[smallest]);
}

#[test]
#[ignore = "large size: twelve batch proofs, about 10 GB each, run one after another"]
fn tensix_fuzz_accepted_jobs_prove_large() {
    let cases = accepted();
    let picked: Vec<&FixtureCase> = cases.iter().take(12).collect();
    assert_eq!(picked.len(), 12);
    prove_cases(&picked);
}
