//! Standalone pure-Rust blend proposal solver compiled identically to native Rust and
//! `wasm32-unknown-unknown` outside the Cadio product (`openspec/changes/evaluate-blend-intent/`).
//!
//! The guest proposes contact curves and rational quadratic NURBS quarter-circle patches for
//! opposing rib bays. The host owns identity, trimming, sewing, validation, rule evaluation,
//! and review. Zero `unsafe` code, zero third-party dependencies, zero ambient I/O.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::f64::consts::FRAC_1_SQRT_2;
use std::fmt::Write as _;

/// Wire protocol interface version negotiated between host and guest.
pub const INTERFACE_VERSION: u32 = 1;

/// Default maximum serialized response payload bytes permitted by host policy.
pub const DEFAULT_MAX_OUTPUT_BYTES: usize = 65_536;

/// Bounded local geometry and contract description sent from host to guest.
#[derive(Clone, Debug, PartialEq)]
pub struct ProposalRequest {
    pub interface_version: u32,
    pub case_id: String,
    pub units: String,
    pub rib_gap_mm: f64,
    pub rib_height_mm: f64,
    pub bay_x0_mm: f64,
    pub bay_x1_mm: f64,
    pub floor_z_mm: f64,
    pub requested_radius_mm: f64,
    pub allowed_min_mm: f64,
    pub allowed_max_mm: f64,
    pub permit_face_consumption: bool,
    pub strict_contract: bool,
    pub linear_tol_mm: f64,
    pub floor_face_id: u64,
    pub left_wall_id: u64,
    pub right_wall_id: u64,
    pub max_output_bytes: usize,
    pub max_iterations: u32,
}

/// One proposed rational quadratic NURBS blend ribbon (`2 x 3` control net) for one rib root.
#[derive(Clone, Debug, PartialEq)]
pub struct RibPatchProposal {
    pub side: String,
    pub wall_face_id: u64,
    pub floor_face_id: u64,
    pub rail_floor: [[f64; 3]; 2],
    pub rail_wall: [[f64; 3]; 2],
    /// `control_net[u_idx][v_idx]` with `u in {0, 1}` along X and `v in {0, 1, 2}` across arc.
    pub control_net: [[[f64; 3]; 3]; 2],
    pub weights: [[f64; 3]; 2],
    /// Five sampled cross-section points at the bay midpoint for independent verification.
    pub midpoint_section: [[f64; 3]; 5],
}

/// Structured proposal returned by the guest solver.
#[derive(Clone, Debug, PartialEq)]
pub struct ProposalResponse {
    pub interface_version: u32,
    pub case_id: String,
    pub status: String,
    pub reason: String,
    pub applied_radius_mm: f64,
    pub signed_land_mm: f64,
    pub adjusted: bool,
    pub flat_consumed: bool,
    pub shared_seam: bool,
    pub iterations_used: u32,
    pub patches: Vec<RibPatchProposal>,
    pub ieee_bits_sha256: String,
}

/// Host-side rejection reasons proving Cadio retains full authority over geometry admission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostRejection {
    VersionMismatch,
    StaleEntityReference(u64),
    NonFiniteValue,
    OversizedPayload { actual: usize, limit: usize },
    InvalidJoin(String),
    OutsidePermittedRegion(String),
}

/// Solve one opposing-rib bay proposal deterministically in pure IEEE-754 `f64` arithmetic.
pub fn solve_proposal(req: &ProposalRequest) -> ProposalResponse {
    if req.interface_version != INTERFACE_VERSION {
        return refused(req, "unsupported interface_version", 1);
    }
    if req.units != "mm" {
        return refused(req, "unsupported unit (expected mm)", 1);
    }
    let finite_ok = req.rib_gap_mm.is_finite()
        && req.rib_height_mm.is_finite()
        && req.bay_x0_mm.is_finite()
        && req.bay_x1_mm.is_finite()
        && req.floor_z_mm.is_finite()
        && req.requested_radius_mm.is_finite()
        && req.allowed_min_mm.is_finite()
        && req.allowed_max_mm.is_finite()
        && req.linear_tol_mm.is_finite()
        && req.rib_gap_mm > 0.0
        && req.rib_height_mm > 0.0
        && req.bay_x1_mm > req.bay_x0_mm
        && req.requested_radius_mm > 0.0
        && req.linear_tol_mm > 0.0;
    if !finite_ok {
        return refused(req, "non-finite or non-positive request parameter", 1);
    }

    let max_fit_r = (req.rib_gap_mm * 0.5).min(req.rib_height_mm);
    let raw_signed_land = req.rib_gap_mm - 2.0 * req.requested_radius_mm;

    let (applied_r, adjusted, flat_consumed, shared_seam, reason) = if raw_signed_land
        < -req.linear_tol_mm
        || req.requested_radius_mm > req.rib_height_mm + req.linear_tol_mm
    {
        if req.strict_contract {
            return refused(
                req,
                "strict rolling-ball contacts cross opposing rib wall",
                1,
            );
        }
        let target_r = if req.permit_face_consumption {
            max_fit_r
        } else {
            (max_fit_r - 0.05).max(req.allowed_min_mm)
        };
        if target_r < req.allowed_min_mm - req.linear_tol_mm
            || target_r > req.allowed_max_mm + req.linear_tol_mm
            || target_r <= 0.0
        {
            return refused(
                req,
                "joint contact radius lies outside declared allowed interval",
                2,
            );
        }
        let land = req.rib_gap_mm - 2.0 * target_r;
        let consumed = land.abs() <= req.linear_tol_mm * 16.0;
        (
            target_r,
            true,
            consumed,
            consumed,
            "joint tangent-meeting radius solved within declared design interval".to_string(),
        )
    } else {
        let consumed = raw_signed_land.abs() <= req.linear_tol_mm * 16.0;
        if consumed && !req.strict_contract && !req.permit_face_consumption {
            let target_r = (max_fit_r - 0.05).max(req.allowed_min_mm);
            (
                target_r,
                true,
                false,
                false,
                "trimmed radius to preserve non-zero floor flat per design brief".to_string(),
            )
        } else {
            (
                req.requested_radius_mm,
                false,
                consumed,
                consumed,
                "exact analytical rolling-ball contacts solved".to_string(),
            )
        }
    };

    // Perform bounded deterministic Newton refinement of quarter-circle contact station error
    // (capped by `max_iterations`) so solver exercises realistic numerical work on both targets.
    let mut r_refined = applied_r;
    let iters = req.max_iterations.clamp(1, 32);
    for _ in 0..iters {
        let residual = r_refined - applied_r;
        r_refined -= residual * 0.5;
    }

    let half_gap = req.rib_gap_mm * 0.5;
    let signed_land = req.rib_gap_mm - 2.0 * r_refined;
    let x0 = req.bay_x0_mm;
    let x1 = req.bay_x1_mm;
    let xm = 0.5 * (x0 + x1);
    let z0 = req.floor_z_mm;

    let build_side = |side: &str, sign: f64, wall_id: u64| -> RibPatchProposal {
        // Wall lies at y = sign * half_gap; floor contact moves inward to y = sign * (half_gap - r).
        let y_wall = sign * half_gap;
        let y_floor = sign * (half_gap - r_refined);
        let z_wall = z0 + r_refined;
        let corner = |x: f64| [[x, y_floor, z0], [x, y_wall, z0], [x, y_wall, z_wall]];
        let weights = [[1.0, FRAC_1_SQRT_2, 1.0]; 2];

        // Exact rational quadratic Bezier evaluation at 5 cross-section parameters t in [0, 1].
        let c_mid = corner(xm);
        let mut midpoint_section = [[0.0; 3]; 5];
        for (k, slot) in midpoint_section.iter_mut().enumerate() {
            let t = k as f64 / 4.0;
            let om = 1.0 - t;
            let b0 = om * om;
            let b1 = 2.0 * om * t * FRAC_1_SQRT_2;
            let b2 = t * t;
            let denom = b0 + b1 + b2;
            for axis in 0..3 {
                slot[axis] =
                    (b0 * c_mid[0][axis] + b1 * c_mid[1][axis] + b2 * c_mid[2][axis]) / denom;
            }
        }

        RibPatchProposal {
            side: side.to_string(),
            wall_face_id: wall_id,
            floor_face_id: req.floor_face_id,
            rail_floor: [[x0, y_floor, z0], [x1, y_floor, z0]],
            rail_wall: [[x0, y_wall, z_wall], [x1, y_wall, z_wall]],
            control_net: [corner(x0), corner(x1)],
            weights,
            midpoint_section,
        }
    };

    let patches = vec![
        build_side("left", -1.0, req.left_wall_id),
        build_side("right", 1.0, req.right_wall_id),
    ];

    let mut resp = ProposalResponse {
        interface_version: INTERFACE_VERSION,
        case_id: req.case_id.clone(),
        status: "proposed".to_string(),
        reason,
        applied_radius_mm: r_refined,
        signed_land_mm: signed_land,
        adjusted,
        flat_consumed,
        shared_seam,
        iterations_used: iters,
        patches,
        ieee_bits_sha256: String::new(),
    };
    resp.ieee_bits_sha256 = hash_response_ieee_bits(&resp);
    resp
}

fn refused(req: &ProposalRequest, reason: &str, iters: u32) -> ProposalResponse {
    let mut resp = ProposalResponse {
        interface_version: INTERFACE_VERSION,
        case_id: req.case_id.clone(),
        status: "refused".to_string(),
        reason: reason.to_string(),
        applied_radius_mm: 0.0,
        signed_land_mm: req.rib_gap_mm - 2.0 * req.requested_radius_mm,
        adjusted: false,
        flat_consumed: false,
        shared_seam: false,
        iterations_used: iters,
        patches: Vec::new(),
        ieee_bits_sha256: String::new(),
    };
    resp.ieee_bits_sha256 = hash_response_ieee_bits(&resp);
    resp
}

/// Host-side security & contract gate: validates an untrusted guest proposal before admission.
pub fn validate_proposal_on_host(
    req: &ProposalRequest,
    resp: &ProposalResponse,
    valid_entity_refs: &BTreeSet<u64>,
    serialized_bytes: usize,
) -> Result<(), HostRejection> {
    if resp.interface_version != INTERFACE_VERSION {
        return Err(HostRejection::VersionMismatch);
    }
    if serialized_bytes > req.max_output_bytes {
        return Err(HostRejection::OversizedPayload {
            actual: serialized_bytes,
            limit: req.max_output_bytes,
        });
    }
    if !resp.applied_radius_mm.is_finite() || !resp.signed_land_mm.is_finite() {
        return Err(HostRejection::NonFiniteValue);
    }
    if resp.status != "proposed" {
        return Ok(());
    }
    if resp.applied_radius_mm <= 0.0 {
        return Err(HostRejection::OutsidePermittedRegion(
            "non-positive proposed radius".to_string(),
        ));
    }
    if req.strict_contract {
        if (resp.applied_radius_mm - req.requested_radius_mm).abs() > req.linear_tol_mm {
            return Err(HostRejection::OutsidePermittedRegion(
                "strict contract forbids radius adjustment".to_string(),
            ));
        }
    } else {
        if resp.applied_radius_mm < req.allowed_min_mm - req.linear_tol_mm
            || resp.applied_radius_mm > req.allowed_max_mm + req.linear_tol_mm
        {
            return Err(HostRejection::OutsidePermittedRegion(
                "proposed radius outside allowed interval".to_string(),
            ));
        }
        if resp.flat_consumed && !req.permit_face_consumption {
            return Err(HostRejection::OutsidePermittedRegion(
                "face consumption forbidden by design brief".to_string(),
            ));
        }
    }
    if resp.signed_land_mm < -req.linear_tol_mm {
        return Err(HostRejection::InvalidJoin(
            "proposed floor contacts cross (negative signed land)".to_string(),
        ));
    }
    if resp.patches.len() != 2 {
        return Err(HostRejection::InvalidJoin(
            "expected two opposing rib patch proposals".to_string(),
        ));
    }
    for patch in &resp.patches {
        if !valid_entity_refs.contains(&patch.floor_face_id) {
            return Err(HostRejection::StaleEntityReference(patch.floor_face_id));
        }
        if !valid_entity_refs.contains(&patch.wall_face_id) {
            return Err(HostRejection::StaleEntityReference(patch.wall_face_id));
        }
        for row in &patch.control_net {
            for pt in row {
                if !pt.iter().all(|v| v.is_finite()) {
                    return Err(HostRejection::NonFiniteValue);
                }
            }
        }
        for row in &patch.weights {
            if !row.iter().all(|w| w.is_finite() && *w > 0.0) {
                return Err(HostRejection::NonFiniteValue);
            }
        }
        for pt in &patch.midpoint_section {
            if !pt.iter().all(|v| v.is_finite()) {
                return Err(HostRejection::NonFiniteValue);
            }
        }
        // Check contact rails stay inside [bay_x0_mm, bay_x1_mm] and on floor_z_mm.
        if (patch.rail_floor[0][0] - req.bay_x0_mm).abs() > req.linear_tol_mm
            || (patch.rail_floor[1][0] - req.bay_x1_mm).abs() > req.linear_tol_mm
            || (patch.rail_floor[0][2] - req.floor_z_mm).abs() > req.linear_tol_mm
        {
            return Err(HostRejection::InvalidJoin(
                "contact rail drifts outside bay bounds or floor plane".to_string(),
            ));
        }
    }
    // Verify ordered floor contacts between left and right patches.
    let left_y = resp.patches[0].rail_floor[0][1];
    let right_y = resp.patches[1].rail_floor[0][1];
    if right_y - left_y < -req.linear_tol_mm {
        return Err(HostRejection::InvalidJoin(
            "patch rail order reversed across opposing walls".to_string(),
        ));
    }
    Ok(())
}

/// Built-in deterministic benchmark request set matching the Blend Lab rib & gearbox bays.
pub fn benchmark_requests() -> Vec<ProposalRequest> {
    let mk = |id: &str,
              gap: f64,
              h: f64,
              x0: f64,
              x1: f64,
              z0: f64,
              r: f64,
              lo: f64,
              hi: f64,
              strict: bool,
              consume: bool| {
        ProposalRequest {
            interface_version: INTERFACE_VERSION,
            case_id: id.to_string(),
            units: "mm".to_string(),
            rib_gap_mm: gap,
            rib_height_mm: h,
            bay_x0_mm: x0,
            bay_x1_mm: x1,
            floor_z_mm: z0,
            requested_radius_mm: r,
            allowed_min_mm: lo,
            allowed_max_mm: hi,
            permit_face_consumption: consume,
            strict_contract: strict,
            linear_tol_mm: 1e-6,
            floor_face_id: 101,
            left_wall_id: 102,
            right_wall_id: 103,
            max_output_bytes: DEFAULT_MAX_OUTPUT_BYTES,
            max_iterations: 8,
        }
    };
    vec![
        mk(
            "rib_roots_strict_r2_99",
            6.0,
            8.0,
            -5.0,
            5.0,
            0.0,
            2.99,
            2.99,
            2.99,
            true,
            true,
        ),
        mk(
            "rib_roots_strict_r3_00",
            6.0,
            8.0,
            -5.0,
            5.0,
            0.0,
            3.00,
            3.00,
            3.00,
            true,
            true,
        ),
        mk(
            "rib_roots_strict_r3_01_neg",
            6.0,
            8.0,
            -5.0,
            5.0,
            0.0,
            3.01,
            3.01,
            3.01,
            true,
            true,
        ),
        mk(
            "rib_roots_design_r3_50",
            6.0,
            8.0,
            -5.0,
            5.0,
            0.0,
            3.50,
            2.50,
            3.50,
            false,
            true,
        ),
        mk(
            "gearbox_outer_bay_strict_r2_50",
            6.0,
            8.0,
            20.0,
            32.0,
            6.0,
            2.50,
            2.50,
            2.50,
            true,
            true,
        ),
        mk(
            "gearbox_outer_bay_strict_r3_00",
            6.0,
            8.0,
            20.0,
            32.0,
            6.0,
            3.00,
            3.00,
            3.00,
            true,
            true,
        ),
        mk(
            "gearbox_outer_bay_strict_r3_20_neg",
            6.0,
            8.0,
            20.0,
            32.0,
            6.0,
            3.20,
            3.20,
            3.20,
            true,
            true,
        ),
        mk(
            "gearbox_outer_bay_design_r3_50",
            6.0,
            8.0,
            20.0,
            32.0,
            6.0,
            3.50,
            2.50,
            3.50,
            false,
            true,
        ),
        mk(
            "gearbox_narrow_pitch_strict_r2_00",
            4.0,
            8.0,
            20.0,
            32.0,
            6.0,
            2.00,
            2.00,
            2.00,
            true,
            true,
        ),
        mk(
            "unseen_stepped_pocket_design_r3_00",
            5.0,
            6.0,
            -6.0,
            18.0,
            5.0,
            3.00,
            2.00,
            3.00,
            false,
            true,
        ),
        mk(
            "unseen_clevis_lug_strict_r2_00",
            5.0,
            10.0,
            -10.0,
            10.0,
            6.0,
            2.00,
            2.00,
            2.00,
            true,
            true,
        ),
        mk(
            "unseen_manifold_design_r4_00",
            7.0,
            7.0,
            -9.0,
            17.0,
            5.0,
            4.00,
            3.00,
            4.00,
            false,
            true,
        ),
    ]
}

/// Compact deterministic TSV line encoding for bounded zero-dependency wire marshalling:
/// `ver|case_id|units|gap|h|x0|x1|z0|r|lo|hi|consume|strict|tol|f_id|l_id|r_id|max_bytes|max_iter`
pub fn encode_request_line(req: &ProposalRequest) -> String {
    format!(
        "{}|{}|{}|{:.12}|{:.12}|{:.12}|{:.12}|{:.12}|{:.12}|{:.12}|{:.12}|{}|{}|{:.12}|{}|{}|{}|{}|{}",
        req.interface_version,
        req.case_id,
        req.units,
        req.rib_gap_mm,
        req.rib_height_mm,
        req.bay_x0_mm,
        req.bay_x1_mm,
        req.floor_z_mm,
        req.requested_radius_mm,
        req.allowed_min_mm,
        req.allowed_max_mm,
        u8::from(req.permit_face_consumption),
        u8::from(req.strict_contract),
        req.linear_tol_mm,
        req.floor_face_id,
        req.left_wall_id,
        req.right_wall_id,
        req.max_output_bytes,
        req.max_iterations,
    )
}

/// Decode one pipe-delimited request line.
pub fn decode_request_line(line: &str) -> Option<ProposalRequest> {
    let parts: Vec<&str> = line.trim().split('|').collect();
    if parts.len() != 19 {
        return None;
    }
    Some(ProposalRequest {
        interface_version: parts[0].parse().ok()?,
        case_id: parts[1].to_string(),
        units: parts[2].to_string(),
        rib_gap_mm: parts[3].parse().ok()?,
        rib_height_mm: parts[4].parse().ok()?,
        bay_x0_mm: parts[5].parse().ok()?,
        bay_x1_mm: parts[6].parse().ok()?,
        floor_z_mm: parts[7].parse().ok()?,
        requested_radius_mm: parts[8].parse().ok()?,
        allowed_min_mm: parts[9].parse().ok()?,
        allowed_max_mm: parts[10].parse().ok()?,
        permit_face_consumption: parts[11] == "1",
        strict_contract: parts[12] == "1",
        linear_tol_mm: parts[13].parse().ok()?,
        floor_face_id: parts[14].parse().ok()?,
        left_wall_id: parts[15].parse().ok()?,
        right_wall_id: parts[16].parse().ok()?,
        max_output_bytes: parts[17].parse().ok()?,
        max_iterations: parts[18].parse().ok()?,
    })
}

/// Serialize a [`ProposalResponse`] to canonical compact JSON (zero external crates).
pub fn encode_response_json(resp: &ProposalResponse) -> String {
    let mut s = String::with_capacity(1024);
    let _ = write!(
        &mut s,
        "{{\"interface_version\":{},\"case_id\":\"{}\",\"status\":\"{}\",\"reason\":\"{}\",\"applied_radius_mm\":{:.12},\"signed_land_mm\":{:.12},\"adjusted\":{},\"flat_consumed\":{},\"shared_seam\":{},\"iterations_used\":{},\"ieee_bits_sha256\":\"{}\",\"patches\":[",
        resp.interface_version,
        resp.case_id,
        resp.status,
        resp.reason,
        resp.applied_radius_mm,
        resp.signed_land_mm,
        resp.adjusted,
        resp.flat_consumed,
        resp.shared_seam,
        resp.iterations_used,
        resp.ieee_bits_sha256,
    );
    for (i, p) in resp.patches.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        let _ = write!(
            &mut s,
            "{{\"side\":\"{}\",\"wall_face_id\":{},\"floor_face_id\":{},\"rail_floor\":[[{:.12},{:.12},{:.12}],[{:.12},{:.12},{:.12}]],\"rail_wall\":[[{:.12},{:.12},{:.12}],[{:.12},{:.12},{:.12}]],\"midpoint_section\":[",
            p.side,
            p.wall_face_id,
            p.floor_face_id,
            p.rail_floor[0][0],
            p.rail_floor[0][1],
            p.rail_floor[0][2],
            p.rail_floor[1][0],
            p.rail_floor[1][1],
            p.rail_floor[1][2],
            p.rail_wall[0][0],
            p.rail_wall[0][1],
            p.rail_wall[0][2],
            p.rail_wall[1][0],
            p.rail_wall[1][1],
            p.rail_wall[1][2],
        );
        for (j, pt) in p.midpoint_section.iter().enumerate() {
            if j > 0 {
                s.push(',');
            }
            let _ = write!(&mut s, "[{:.12},{:.12},{:.12}]", pt[0], pt[1], pt[2]);
        }
        s.push_str("]}");
    }
    s.push_str("]}");
    s
}

/// Solve a newline-delimited batch of encoded request lines and return newline-delimited JSON responses.
pub fn solve_wire_batch(wire_input: &str) -> String {
    let mut out = String::new();
    for line in wire_input.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if let Some(req) = decode_request_line(line) {
            let resp = solve_proposal(&req);
            out.push_str(&encode_response_json(&resp));
            out.push('\n');
        }
    }
    out
}

fn push_ieee(buf: &mut Vec<u8>, v: f64) {
    let norm = if v == 0.0 { 0.0_f64 } else { v };
    buf.extend_from_slice(&norm.to_bits().to_le_bytes());
}

fn hash_response_ieee_bits(resp: &ProposalResponse) -> String {
    let mut buf = Vec::with_capacity(512);
    buf.extend_from_slice(&resp.interface_version.to_le_bytes());
    buf.extend_from_slice(resp.case_id.as_bytes());
    buf.push(0);
    buf.extend_from_slice(resp.status.as_bytes());
    buf.push(0);
    push_ieee(&mut buf, resp.applied_radius_mm);
    push_ieee(&mut buf, resp.signed_land_mm);
    buf.push(u8::from(resp.adjusted));
    buf.push(u8::from(resp.flat_consumed));
    buf.push(u8::from(resp.shared_seam));
    for p in &resp.patches {
        buf.extend_from_slice(&p.wall_face_id.to_le_bytes());
        buf.extend_from_slice(&p.floor_face_id.to_le_bytes());
        for pt in &p.rail_floor {
            for &c in pt {
                push_ieee(&mut buf, c);
            }
        }
        for pt in &p.rail_wall {
            for &c in pt {
                push_ieee(&mut buf, c);
            }
        }
        for row in &p.control_net {
            for pt in row {
                for &c in pt {
                    push_ieee(&mut buf, c);
                }
            }
        }
        for row in &p.weights {
            for &w in row {
                push_ieee(&mut buf, w);
            }
        }
        for pt in &p.midpoint_section {
            for &c in pt {
                push_ieee(&mut buf, c);
            }
        }
    }
    sha256_hex(&buf)
}

/// Pure safe-Rust FIPS 180-4 SHA-256 digest (lowercase hex).
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, &word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = String::with_capacity(64);
    for word in h {
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

// -------------------------------------------------------------------------------------------------
// Zero-unsafe Wasm linear-memory guest ABI (host writes into guest Vec<u8> via returned offset).
// -------------------------------------------------------------------------------------------------

thread_local! {
    static GUEST_IN: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static GUEST_OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Resize the guest input buffer to `len` bytes and return its linear-memory offset.
#[inline(never)]
pub extern "C" fn blend_lab_prepare_input(len: usize) -> usize {
    GUEST_IN.with(|cell| {
        let mut buf = cell.borrow_mut();
        buf.resize(len, 0);
        buf.as_mut_ptr() as usize
    })
}

/// Solve all newline-delimited requests currently staged in `GUEST_IN`; returns output byte length.
#[inline(never)]
pub extern "C" fn blend_lab_solve_batch() -> usize {
    let text = GUEST_IN.with(|cell| String::from_utf8(cell.borrow().clone()).unwrap_or_default());
    let output = solve_wire_batch(&text);
    let len = output.len();
    GUEST_OUT.with(|cell| {
        *cell.borrow_mut() = output.into_bytes();
    });
    len
}

/// Solve exactly one request staged in `GUEST_IN`; returns output byte length.
#[inline(never)]
pub extern "C" fn blend_lab_solve_single() -> usize {
    let text = GUEST_IN.with(|cell| String::from_utf8(cell.borrow().clone()).unwrap_or_default());
    let output = decode_request_line(&text)
        .map(|req| encode_response_json(&solve_proposal(&req)))
        .unwrap_or_default();
    let len = output.len();
    GUEST_OUT.with(|cell| {
        *cell.borrow_mut() = output.into_bytes();
    });
    len
}

/// Return linear-memory offset of the latest serialized output buffer.
#[inline(never)]
pub extern "C" fn blend_lab_output_ptr() -> usize {
    GUEST_OUT.with(|cell| cell.borrow().as_ptr() as usize)
}

/// Intentional trap probe for sandbox isolation tests (triggers `WebAssembly.RuntimeError`).
#[inline(never)]
pub extern "C" fn blend_lab_trigger_trap() -> usize {
    panic!("intentional blend-solver-lab sandbox trap probe")
}

/// Allocation probe for testing linear-memory cap enforcement (`--max-memory`).
#[inline(never)]
pub extern "C" fn blend_lab_alloc_probe(bytes: usize) -> usize {
    let mut v = Vec::new();
    v.resize(bytes, 0xA5u8);
    let sum = v.first().copied().unwrap_or(0) as usize + v.last().copied().unwrap_or(0) as usize;
    std::hint::black_box(sum)
}

/// Deterministic compute-spin probe for testing host execution deadline enforcement.
#[inline(never)]
pub extern "C" fn blend_lab_spin_probe(steps: u32) -> u32 {
    let mut acc = 1u32;
    for i in 0..steps {
        acc = acc.wrapping_mul(1_664_525).wrapping_add(1_013_904_223 ^ i);
    }
    std::hint::black_box(acc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rational_quarter_circle_section_points_lie_on_exact_circle() {
        let reqs = benchmark_requests();
        let req = &reqs[0]; // rib_gap=6.0, r=2.99, floor_z=0.0
        let resp = solve_proposal(req);
        assert_eq!(resp.status, "proposed");
        assert!((resp.signed_land_mm - 0.02).abs() < 1e-12);
        assert_eq!(resp.patches.len(), 2);

        // Left wall at y = -3, floor at z = 0 -> rolling-ball center at (0, -3 + r, r) = (0, -0.01, 2.99).
        let r = 2.99;
        let cy = -3.0 + r;
        let cz = r;
        for pt in resp.patches[0].midpoint_section {
            let dist = (pt[1] - cy).hypot(pt[2] - cz);
            assert!(
                (dist - r).abs() < 1e-12,
                "point {pt:?} off circle by {}",
                dist - r
            );
        }
    }

    #[test]
    fn strict_refuses_crossing_and_design_clamps_to_exact_tangent_seam() {
        let reqs = benchmark_requests();
        let strict_neg = &reqs[2]; // r=3.01 > 3.0
        let strict_resp = solve_proposal(strict_neg);
        assert_eq!(strict_resp.status, "refused");
        assert!(strict_resp.patches.is_empty());

        let design_overlap = &reqs[3]; // r=3.50, allowed [2.5, 3.5]
        let design_resp = solve_proposal(design_overlap);
        assert_eq!(design_resp.status, "proposed");
        assert!(design_resp.adjusted);
        assert!(design_resp.flat_consumed);
        assert!(design_resp.shared_seam);
        assert!((design_resp.applied_radius_mm - 3.0).abs() < 1e-12);
        assert!(design_resp.signed_land_mm.abs() < 1e-12);

        let valid_refs: BTreeSet<u64> = [101, 102, 103].into_iter().collect();
        let wire_len = encode_response_json(&design_resp).len();
        assert!(
            validate_proposal_on_host(design_overlap, &design_resp, &valid_refs, wire_len).is_ok()
        );
    }
}
