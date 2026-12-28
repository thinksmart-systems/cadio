//! Native benchmark runner and Wasm export anchor for `blend-solver-lab`.

use std::collections::BTreeSet;
use std::env;
use std::io::{self, Read};

use blend_solver_lab::{
    HostRejection, benchmark_requests, blend_lab_alloc_probe, blend_lab_output_ptr,
    blend_lab_prepare_input, blend_lab_solve_batch, blend_lab_solve_single, blend_lab_spin_probe,
    blend_lab_trigger_trap, decode_request_line, encode_request_line, encode_response_json,
    sha256_hex, solve_proposal, solve_wire_batch, validate_proposal_on_host,
};

#[cfg(target_arch = "wasm32")]
fn main() {
    // Keep all guest ABI functions referenced so `--export-all` retains them with zero `unsafe`.
    let _ = std::hint::black_box((
        blend_lab_prepare_input as extern "C" fn(usize) -> usize,
        blend_lab_solve_batch as extern "C" fn() -> usize,
        blend_lab_solve_single as extern "C" fn() -> usize,
        blend_lab_output_ptr as extern "C" fn() -> usize,
        blend_lab_trigger_trap as extern "C" fn() -> usize,
        blend_lab_alloc_probe as extern "C" fn(usize) -> usize,
        blend_lab_spin_probe as extern "C" fn(u32) -> u32,
    ));
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::time::Instant;

    let args: Vec<String> = env::args().collect();
    if args.iter().any(|a| a == "--dump-wire") {
        for req in benchmark_requests() {
            println!("{}", encode_request_line(&req));
        }
        return;
    }

    if args.iter().any(|a| a == "--solve-stdin") {
        let mut buf = String::new();
        let _ = io::stdin().read_to_string(&mut buf);
        print!("{}", solve_wire_batch(&buf));
        return;
    }

    // Default: run native benchmark (batched vs per-case + host adversarial validator checks).
    let iterations: usize = args
        .windows(2)
        .find(|w| w[0] == "--iters")
        .and_then(|w| w[1].parse().ok())
        .unwrap_or(50);

    let reqs = benchmark_requests();
    let wire_lines: Vec<String> = reqs.iter().map(encode_request_line).collect();
    let wire_batch = format!("{}\n", wire_lines.join("\n"));

    // 1. Direct in-process Rust solve (zero serialization).
    let t0 = Instant::now();
    let mut direct_out = Vec::with_capacity(reqs.len());
    for _ in 0..iterations {
        direct_out.clear();
        for req in &reqs {
            direct_out.push(solve_proposal(req));
        }
    }
    let direct_us = t0.elapsed().as_secs_f64() * 1e6 / iterations as f64;

    // 2. Wire-marshalled batched solve (1 batch call per iteration).
    let t1 = Instant::now();
    let mut batch_json = String::new();
    for _ in 0..iterations {
        batch_json = solve_wire_batch(&wire_batch);
    }
    let batch_total_us = t1.elapsed().as_secs_f64() * 1e6 / iterations as f64;

    // 3. Wire-marshalled per-case solve (`N` calls per iteration).
    let t2 = Instant::now();
    let mut single_joined = String::new();
    for _ in 0..iterations {
        single_joined.clear();
        for line in &wire_lines {
            if let Some(req) = decode_request_line(line) {
                let resp = solve_proposal(&req);
                single_joined.push_str(&encode_response_json(&resp));
                single_joined.push('\n');
            }
        }
    }
    let per_case_total_us = t2.elapsed().as_secs_f64() * 1e6 / iterations as f64;

    // 4. Verify host-side validator accepts all valid benchmark outputs and rejects 8 adversarial cases.
    let valid_refs: BTreeSet<u64> = [101, 102, 103].into_iter().collect();
    let all_valid_accepted = reqs.iter().zip(&direct_out).all(|(req, resp)| {
        let bytes = encode_response_json(resp).len();
        validate_proposal_on_host(req, resp, &valid_refs, bytes).is_ok()
    });

    let sample_req = &reqs[0];
    let sample_resp = &direct_out[0];
    let mut adversarial_rejected = 0usize;
    let adversarial_total = 8usize;

    // 4a. Version mismatch
    let mut bad = sample_resp.clone();
    bad.interface_version = 99;
    if matches!(
        validate_proposal_on_host(sample_req, &bad, &valid_refs, 512),
        Err(HostRejection::VersionMismatch)
    ) {
        adversarial_rejected += 1;
    }
    // 4b. Stale entity ref
    let mut bad = sample_resp.clone();
    bad.patches[0].wall_face_id = 999_999;
    if matches!(
        validate_proposal_on_host(sample_req, &bad, &valid_refs, 512),
        Err(HostRejection::StaleEntityReference(999_999))
    ) {
        adversarial_rejected += 1;
    }
    // 4c. Non-finite coordinate
    let mut bad = sample_resp.clone();
    bad.patches[0].control_net[0][1][1] = f64::NAN;
    if matches!(
        validate_proposal_on_host(sample_req, &bad, &valid_refs, 512),
        Err(HostRejection::NonFiniteValue)
    ) {
        adversarial_rejected += 1;
    }
    // 4d. Oversized response
    if matches!(
        validate_proposal_on_host(
            sample_req,
            sample_resp,
            &valid_refs,
            sample_req.max_output_bytes + 1
        ),
        Err(HostRejection::OversizedPayload { .. })
    ) {
        adversarial_rejected += 1;
    }
    // 4e. Crossed contacts (invalid join)
    let mut bad = sample_resp.clone();
    bad.signed_land_mm = -0.25;
    if matches!(
        validate_proposal_on_host(sample_req, &bad, &valid_refs, 512),
        Err(HostRejection::InvalidJoin(_))
    ) {
        adversarial_rejected += 1;
    }
    // 4f. Edit outside permitted region (radius shrunk under strict contract)
    let mut bad = sample_resp.clone();
    bad.applied_radius_mm = 1.0;
    if matches!(
        validate_proposal_on_host(sample_req, &bad, &valid_refs, 512),
        Err(HostRejection::OutsidePermittedRegion(_))
    ) {
        adversarial_rejected += 1;
    }
    // 4g. Lying control net (scalar applied_radius_mm valid, but NURBS weights bulge off circle)
    let mut bad = sample_resp.clone();
    bad.patches[0].weights[0][1] = 2.0;
    if matches!(
        validate_proposal_on_host(sample_req, &bad, &valid_refs, 512),
        Err(HostRejection::OutsidePermittedRegion(_))
    ) {
        adversarial_rejected += 1;
    }
    // 4h. Out-of-bay control net (scalar applied_radius_mm valid, control point outside bay X span)
    let mut bad = sample_resp.clone();
    bad.patches[0].control_net[1][2][0] = sample_req.bay_x1_mm + 2.0;
    if matches!(
        validate_proposal_on_host(sample_req, &bad, &valid_refs, 512),
        Err(HostRejection::OutsidePermittedRegion(_))
    ) {
        adversarial_rejected += 1;
    }

    // Keep Wasm symbols referenced cleanly without unused warnings.
    let _ = (
        blend_lab_prepare_input as extern "C" fn(usize) -> usize,
        blend_lab_solve_batch as extern "C" fn() -> usize,
        blend_lab_solve_single as extern "C" fn() -> usize,
        blend_lab_output_ptr as extern "C" fn() -> usize,
        blend_lab_trigger_trap as extern "C" fn() -> usize,
        blend_lab_alloc_probe as extern "C" fn(usize) -> usize,
        blend_lab_spin_probe as extern "C" fn(u32) -> u32,
    );

    let batch_sha = sha256_hex(batch_json.as_bytes());
    let single_sha = sha256_hex(single_joined.as_bytes());

    println!(
        "{{\"cases\":{},\"iterations\":{},\"direct_solve_us\":{:.3},\"batch_total_us\":{:.3},\"per_case_total_us\":{:.3},\"batch_sha256\":\"{}\",\"single_sha256\":\"{}\",\"batch_equals_single\":{},\"all_valid_accepted\":{},\"adversarial_rejected\":{},\"adversarial_total\":{}}}",
        reqs.len(),
        iterations,
        direct_us,
        batch_total_us,
        per_case_total_us,
        batch_sha,
        single_sha,
        batch_sha == single_sha,
        all_valid_accepted,
        adversarial_rejected,
        adversarial_total
    );
}
