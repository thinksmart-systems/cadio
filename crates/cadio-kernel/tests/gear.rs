//! Integration tests for `cadio_kernel::gear`: exact involute spur & helical gears,
//! closed-form involute flank verification, pitch-circle tooth thickness, helical twist,
//! DIN 6885 keyway bore, K0 determinism, and typed refusals for degenerate/invalid inputs.

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]

use std::f64::consts::{PI, TAU};

use cadio_kernel::KernelError;
use cadio_kernel::gear::{GearSpec, build_gear, involute_fn, involute_point};
use cadio_kernel::mass;
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_kernel::validate::validate;
use cadio_model::{Body, CurveDef, Point2, Tolerance};

fn body_fingerprint(body: &Body) -> (Vec<u64>, Vec<[u64; 3]>, Vec<u64>, Vec<u64>) {
    let verts = body.vertices.iter().map(|v| v.id.value()).collect();
    let coords = body
        .vertices
        .iter()
        .map(|v| {
            [
                v.point.x.to_bits(),
                v.point.y.to_bits(),
                v.point.z.to_bits(),
            ]
        })
        .collect();
    let edges = body.edges.iter().map(|e| e.id.value()).collect();
    let faces = body
        .shells
        .iter()
        .flat_map(|s| s.faces.iter().map(|f| f.id.value()))
        .collect();
    (verts, coords, edges, faces)
}

/// Measure minimum Euclidean distance from a 2D point `(x, y)` on a tooth flank to the nearest
/// exact involute curve across all `z` teeth (right or left flank).
fn distance_to_exact_involute(
    pt: Point2,
    teeth: usize,
    r_b: f64,
    base_half_angle: f64,
    phase_offset: f64,
) -> f64 {
    let r = pt.x.hypot(pt.y);
    if r <= r_b {
        return (r_b - r).abs();
    }
    let phi = ((r / r_b).powi(2) - 1.0).sqrt();
    let canonical = involute_point(r_b, phi);
    let pitch = TAU / teeth as f64;
    let mut best = f64::INFINITY;
    for k in 0..teeth {
        let center = pitch * k as f64 + phase_offset;
        // Right flank
        let a_r = center - base_half_angle;
        let (sr, cr) = a_r.sin_cos();
        let pr = Point2::new(
            canonical.x * cr - canonical.y * sr,
            canonical.x * sr + canonical.y * cr,
        );
        best = best.min(pt.distance(pr));
        // Left flank (mirrored y)
        let a_l = center + base_half_angle;
        let (sl, cl) = a_l.sin_cos();
        let pl = Point2::new(
            canonical.x * cl + canonical.y * sl,
            canonical.x * sl - canonical.y * cl,
        );
        best = best.min(pt.distance(pl));
    }
    best
}

#[test]
fn involute_spur_and_helical_gears_match_exact_flanks_thickness_twist_and_volume() {
    let spur_spec = GearSpec::spur(2.0, 20, 10.0)
        .with_pressure_angle_deg(20.0)
        .with_profile_shift(0.0)
        .with_backlash_mm(0.1)
        .with_root_fillet_mm(0.4)
        .with_bore_diameter_mm(10.0)
        .with_keyway(3.0, 1.4);

    let helical_spec = spur_spec.clone().with_helix_angle_deg(15.0);

    let g_spur = spur_spec.geometry().expect("spur geometry");
    assert!((g_spur.pitch_diameter_mm() - 40.0).abs() < 1e-12);
    assert!((g_spur.base_diameter_mm() - 40.0 * 20.0_f64.to_radians().cos()).abs() < 1e-12);
    let expected_s_p = PI * 2.0 * 0.5 - 0.1;
    assert!((g_spur.pitch_tooth_thickness_mm - expected_s_p).abs() < 1e-12);

    let spur_body = build_gear(&spur_spec, Tolerance::default()).expect("build spur gear");
    validate(&spur_body).expect("spur gear validates");
    let spur_mesh = tessellate(&spur_body, spur_body.tolerance).expect("tessellate spur gear");
    assert!(is_closed(&spur_mesh), "spur gear mesh must be watertight");

    let helical_body = build_gear(&helical_spec, Tolerance::default()).expect("build helical gear");
    validate(&helical_body).expect("helical gear validates");
    let helical_mesh =
        tessellate(&helical_body, helical_body.tolerance).expect("tessellate helical gear");
    assert!(
        is_closed(&helical_mesh),
        "helical gear mesh must be watertight"
    );

    // 1. Verify EVERY active involute flank edge on the spur gear (`z = 0` plane) lies on the
    //    exact mathematical involute within `1e-3 mm`.
    let r_p = g_spur.pitch_radius_mm;
    let r_b = g_spur.base_radius_mm;
    let base_half = g_spur.base_half_angle_rad;
    let mut involute_edges_checked = 0usize;
    let mut pitch_angles_z0: Vec<f64> = Vec::new();
    for edge in &spur_body.edges {
        if let Some(CurveDef::Nurbs(nurbs)) = spur_body.curve(edge.curve) {
            let p0 = nurbs.point_at(0.0);
            let p1 = nurbs.point_at(1.0);
            if p0.z.abs() < 1e-9 && p1.z.abs() < 1e-9 {
                involute_edges_checked += 1;
                for s in 0..=16 {
                    let pt = nurbs.point_at(s as f64 / 16.0);
                    let err = distance_to_exact_involute(
                        Point2::new(pt.x, pt.y),
                        20,
                        r_b,
                        base_half,
                        0.0,
                    );
                    assert!(
                        err <= 1e-3,
                        "spur involute deviation {err:.6} mm exceeds 1e-3 mm"
                    );
                }
                // Bisect to find exact pitch-circle crossing (`r == r_p`).
                let (mut lo, mut hi) = (0.0, 1.0);
                let r_lo = nurbs.point_at(lo).x.hypot(nurbs.point_at(lo).y);
                let ascending = r_lo < r_p;
                for _ in 0..48 {
                    let mid = 0.5 * (lo + hi);
                    let pm = nurbs.point_at(mid);
                    let rm = pm.x.hypot(pm.y);
                    if (rm < r_p) == ascending {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                let p_pitch = nurbs.point_at(0.5 * (lo + hi));
                pitch_angles_z0.push(p_pitch.y.atan2(p_pitch.x).rem_euclid(TAU));
            }
        }
    }
    assert_eq!(
        involute_edges_checked, 40,
        "20-tooth spur gear has 40 bottom involute flank edges"
    );

    // 2. Measure pitch-circle circular tooth thickness on tooth 0 (straddling angle 0).
    let right_angle = pitch_angles_z0
        .iter()
        .copied()
        .filter(|&a| a > TAU - 0.2)
        .map(|a| a - TAU)
        .min_by(|a, b| a.abs().total_cmp(&b.abs()))
        .expect("right pitch crossing of tooth 0");
    let left_angle = pitch_angles_z0
        .iter()
        .copied()
        .filter(|&a| a < 0.2)
        .min_by(|a, b| a.abs().total_cmp(&b.abs()))
        .expect("left pitch crossing of tooth 0");
    let measured_tooth_thickness = r_p * (left_angle - right_angle);
    assert!(
        (measured_tooth_thickness - expected_s_p).abs() <= 1e-3,
        "measured pitch tooth thickness {measured_tooth_thickness:.6} vs expected {expected_s_p:.6}"
    );

    // 3. Verify helical gear involute flanks at both `z = 0` and `z = face_width` and exact twist.
    let expected_twist = 2.0 * 10.0 * 15.0_f64.to_radians().tan() / (2.0 * 20.0);
    let mut top_flank_errors = 0usize;
    let mut bottom_tooth0_tip_angle: Option<f64> = None;
    let mut top_tooth0_tip_angle: Option<f64> = None;
    for edge in &helical_body.edges {
        if let Some(CurveDef::Nurbs(nurbs)) = helical_body.curve(edge.curve) {
            let p0 = nurbs.point_at(0.0);
            let p1 = nurbs.point_at(1.0);
            let on_bottom = p0.z.abs() < 1e-9 && p1.z.abs() < 1e-9;
            let on_top = (p0.z - 10.0).abs() < 1e-9 && (p1.z - 10.0).abs() < 1e-9;
            if (on_bottom || on_top) && nurbs.degree == 3 {
                let phase = if on_top { expected_twist } else { 0.0 };
                for s in 0..=12 {
                    let pt = nurbs.point_at(s as f64 / 12.0);
                    let err = distance_to_exact_involute(
                        Point2::new(pt.x, pt.y),
                        20,
                        r_b,
                        base_half,
                        phase,
                    );
                    assert!(
                        err <= 1e-3,
                        "helical involute deviation {err:.6} mm exceeds 1e-3 mm"
                    );
                }
                if on_top {
                    top_flank_errors += 1;
                }
            }
            // Tip arc curves at z = 0 and z = 10 have degree 2 and radius r_a.
            if (on_bottom || on_top) && nurbs.degree == 2 {
                let mid = nurbs.point_at(0.5);
                if (mid.x.hypot(mid.y) - g_spur.addendum_radius_mm).abs() < 1e-3 {
                    let ang = mid.y.atan2(mid.x);
                    if on_bottom && ang.abs() < 0.05 {
                        bottom_tooth0_tip_angle = Some(ang);
                    }
                    if on_top && (ang - expected_twist).abs() < 0.05 {
                        top_tooth0_tip_angle = Some(ang);
                    }
                }
            }
        }
    }
    assert_eq!(
        top_flank_errors, 40,
        "40 top involute flanks on helical gear"
    );
    let measured_twist = top_tooth0_tip_angle.expect("top tooth 0 tip")
        - bottom_tooth0_tip_angle.expect("bottom tooth 0 tip");
    assert!(
        (measured_twist - expected_twist).abs() <= 1e-4,
        "helical twist {measured_twist:.6} rad vs expected {expected_twist:.6} rad"
    );

    // 4. Closed-form volume checks (Cavalieri: spur and helical have identical exact volume!).
    let expected_vol = g_spur.exact_volume_mm3().expect("exact volume");
    let spur_vol = mass::volume(&spur_body);
    let helical_vol = mass::volume(&helical_body);
    assert!(
        (spur_vol - expected_vol).abs() / expected_vol < 1e-3,
        "spur volume {spur_vol} vs closed-form {expected_vol}"
    );
    assert!(
        (helical_vol - expected_vol).abs() / expected_vol < 2e-3,
        "helical volume {helical_vol} vs closed-form {expected_vol}"
    );
    assert!(
        (mesh_volume(&spur_mesh) - expected_vol).abs() / expected_vol < 1e-2,
        "spur mesh volume mismatch"
    );
    assert!(
        (mesh_volume(&helical_mesh) - expected_vol).abs() / expected_vol < 1e-2,
        "helical mesh volume mismatch"
    );

    // 5. K0 determinism check.
    let spur_repeat = build_gear(&spur_spec, Tolerance::default()).expect("repeat spur");
    let helical_repeat = build_gear(&helical_spec, Tolerance::default()).expect("repeat helical");
    assert_eq!(body_fingerprint(&spur_body), body_fingerprint(&spur_repeat));
    assert_eq!(
        body_fingerprint(&helical_body),
        body_fingerprint(&helical_repeat)
    );
}

#[test]
fn solid_gear_without_bore_and_large_tooth_gear_validate() {
    // 25° pressure angle (`z = 28`, `r_d = 19.125 > r_b = 19.032`) exercises Case 2 root fillet
    // tangent directly to the involute flank.
    let high_z = GearSpec::spur(1.5, 28, 8.0)
        .with_pressure_angle_deg(25.0)
        .with_root_fillet_mm(0.3)
        .with_bore_diameter_mm(16.0);
    let g_high = high_z.geometry().expect("case-2 geometry");
    assert!(g_high.dedendum_radius_mm > g_high.base_radius_mm);
    let body = build_gear(&high_z, Tolerance::default()).expect("case-2 gear");
    validate(&body).expect("case-2 gear valid");
    assert!(is_closed(&tessellate(&body, body.tolerance).unwrap()));

    // Solid blank gear without bore + positive profile shift + steep helical twist (> 90 deg sub-banded).
    let steep = GearSpec::helical(2.0, 10, 28.0, 35.0).with_profile_shift(0.25);
    let steep_body = build_gear(&steep, Tolerance::default()).expect("steep helical gear");
    validate(&steep_body).expect("steep helical gear valid");
    assert!(is_closed(
        &tessellate(&steep_body, steep_body.tolerance).unwrap()
    ));
    assert!(involute_fn(20.0_f64.to_radians()) > 0.014);
}

#[test]
fn degenerate_and_invalid_gear_inputs_refuse_explicitly() {
    let tol = Tolerance::default();
    let cases = [
        GearSpec::spur(2.0, 4, 10.0),   // z < 5
        GearSpec::spur(0.0, 20, 10.0),  // module <= 0
        GearSpec::spur(-2.0, 20, 10.0), // negative module
        GearSpec::spur(2.0, 20, 0.0),   // face width <= 0
        GearSpec::spur(2.0, 20, 10.0).with_pressure_angle_deg(0.0),
        GearSpec::spur(2.0, 20, 10.0).with_pressure_angle_deg(45.0),
        GearSpec::helical(2.0, 20, 10.0, 60.0), // |helix| >= 60
        GearSpec::helical(2.0, 20, 10.0, -65.0), // |helix| >= 60
        GearSpec::spur(2.0, 6, 10.0).with_profile_shift(-0.6), // severe undercut
        GearSpec::spur(2.0, 20, 10.0).with_profile_shift(2.0), // pointed tip
        GearSpec::spur(2.0, 20, 10.0).with_bore_diameter_mm(35.0), // bore == root dia (35.0)
        GearSpec::spur(2.0, 20, 10.0)
            .with_bore_diameter_mm(32.0)
            .with_keyway(6.0, 2.5), // bore + keyway exceeds root radius 17.5
        GearSpec::spur(2.0, 20, 10.0).with_keyway(3.0, 1.4), // keyway without bore
        GearSpec::spur(f64::NAN, 20, 10.0),     // non-finite
    ];
    for case in cases {
        let err = build_gear(&case, tol).expect_err("must refuse invalid gear");
        assert!(
            matches!(
                err,
                KernelError::Degenerate { .. } | KernelError::Unsupported { .. }
            ),
            "unexpected error for {case:?}: {err:?}"
        );
    }
}
