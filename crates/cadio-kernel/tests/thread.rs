//! Integration tests for `cadio_kernel::thread`: exact ISO 68-1 metric helical threads,
//! cosmetic cylindrical threads, closed-form geometry/volume verification, K0 determinism,
//! and explicit degenerate-input refusals.

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "test fixtures")]

use cadio_kernel::KernelError;
use cadio_kernel::mass;
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_kernel::thread::{Handedness, Iso68Profile, ThreadMode, ThreadSpec, build_thread};
use cadio_kernel::validate::validate;
use cadio_model::{Body, Point3, SurfaceDef, Tolerance};

fn radial_distance(p: Point3) -> f64 {
    p.x.hypot(p.y)
}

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

#[test]
fn iso_m10x1_5_true_helical_thread_matches_iso_68_1_geometry_and_closes() {
    let spec = ThreadSpec::iso_metric(10.0, 1.5, 15.0)
        .with_handedness(Handedness::Right)
        .with_mode(ThreadMode::TrueHelical)
        .with_lead_in_turns(0.5)
        .with_lead_out_turns(0.5);

    let profile = spec.profile().expect("valid M10x1.5 profile");
    let expected_minor = 10.0 - 2.0 * (5.0 / 8.0) * (3.0_f64.sqrt() / 2.0 * 1.5);
    assert!(
        (profile.minor_diameter_mm - expected_minor).abs() < 1e-12,
        "minor diameter formula"
    );
    assert!(
        (profile.minor_diameter_mm - 8.3762).abs() < 1e-3,
        "expected ~8.3762 mm, got {}",
        profile.minor_diameter_mm
    );
    assert!((profile.crest_flat_mm - 1.5 / 8.0).abs() < 1e-12);
    assert!((profile.root_flat_mm - 1.5 / 4.0).abs() < 1e-12);

    let body = build_thread(&spec, Tolerance::default()).expect("build M10x1.5 helical thread");
    validate(&body).expect("helical thread passes B-Rep validation");

    let mesh = tessellate(&body, body.tolerance).expect("tessellate helical thread");
    assert!(!mesh.is_empty());
    assert!(is_closed(&mesh), "helical thread mesh must be watertight");

    // Measure major and minor diameter across the full-depth interior zone `z in [2.0, 13.0]`.
    let mut max_r = 0.0_f64;
    let mut min_r = f64::INFINITY;
    for surface in &body.surfaces {
        if let SurfaceDef::Nurbs(nurbs) = surface {
            let ([u0, u1], [v0, v1]) = nurbs.domain();
            for iu in 0..=4 {
                let u = u0 + (u1 - u0) * (iu as f64 / 4.0);
                for jv in 0..=16 {
                    let v = v0 + (v1 - v0) * (jv as f64 / 16.0);
                    let p = cadio_kernel::nurbs::evaluate(nurbs, u, v).0;
                    if (2.0..=13.0).contains(&p.z) {
                        let r = radial_distance(p);
                        max_r = max_r.max(r);
                        min_r = min_r.min(r);
                    }
                }
            }
        }
    }
    let measured_major = 2.0 * max_r;
    let measured_minor = 2.0 * min_r;
    assert!(
        (measured_major - 10.0).abs() <= 1e-3,
        "major diameter {measured_major} must match 10.000 ± 1e-3 mm"
    );
    assert!(
        (measured_minor - expected_minor).abs() <= 1e-2,
        "minor diameter {measured_minor} must match {expected_minor:.4} ± 1e-2 mm"
    );

    // Measure axial crest spacing along the `+X` ray (`theta = 0`, `y ~ 0, x > 0`) on the
    // crest strip carrier surfaces (every 4th NURBS surface starting at index 0 is the crest strip).
    let mut crest_zs: Vec<f64> = Vec::new();
    for surface in &body.surfaces {
        if let SurfaceDef::Nurbs(nurbs) = surface {
            let ([u0, u1], [v0, v1]) = nurbs.domain();
            let u_mid = 0.5 * (u0 + u1);
            let p_mid = cadio_kernel::nurbs::evaluate(nurbs, u_mid, 0.5 * (v0 + v1)).0;
            if (radial_distance(p_mid) - 5.0).abs() > 1e-3 {
                continue;
            }
            // Locate exact crossing of `y == 0, x > 0` along `u_mid` via bisection on `atan2(y, x)`.
            let samples = 64;
            let mut prev_v = v0;
            let mut prev_p = cadio_kernel::nurbs::evaluate(nurbs, u_mid, prev_v).0;
            for step in 1..=samples {
                let v = v0 + (v1 - v0) * (step as f64 / samples as f64);
                let p = cadio_kernel::nurbs::evaluate(nurbs, u_mid, v).0;
                if prev_p.x > 0.0 && p.x > 0.0 && prev_p.y <= 0.0 && p.y >= 0.0 {
                    let (mut lo, mut hi) = (prev_v, v);
                    for _ in 0..48 {
                        let mid = 0.5 * (lo + hi);
                        let pm = cadio_kernel::nurbs::evaluate(nurbs, u_mid, mid).0;
                        if pm.y < 0.0 {
                            lo = mid;
                        } else {
                            hi = mid;
                        }
                    }
                    let z_hit = cadio_kernel::nurbs::evaluate(nurbs, u_mid, 0.5 * (lo + hi))
                        .0
                        .z;
                    if (2.0..=13.0).contains(&z_hit) {
                        crest_zs.push(z_hit);
                    }
                }
                prev_v = v;
                prev_p = p;
            }
        }
    }
    crest_zs.sort_by(f64::total_cmp);
    crest_zs.dedup_by(|a, b| (*a - *b).abs() < 1e-3);
    assert!(
        crest_zs.len() >= 6,
        "expected >= 6 full-depth crests at +X ray, found {:?}",
        crest_zs
    );
    for pair in crest_zs.windows(2) {
        let spacing = pair[1] - pair[0];
        assert!(
            (spacing - 1.5).abs() <= 1e-4,
            "axial crest spacing {spacing:.6} must equal 1.500 ± 1e-4 mm (pair: {pair:?})"
        );
    }

    // Closed-form volume agreement against exact analytical integral.
    let expected_vol = spec.exact_volume_mm3().expect("exact volume");
    let kernel_vol = mass::volume(&body);
    let tri_vol = mesh_volume(&mesh);
    assert!(
        (kernel_vol - expected_vol).abs() / expected_vol < 2e-3,
        "kernel volume {kernel_vol} vs analytical {expected_vol}"
    );
    assert!(
        (tri_vol - expected_vol).abs() / expected_vol < 1e-2,
        "mesh volume {tri_vol} vs analytical {expected_vol}"
    );

    // K0 byte-identical determinism on repeat evaluation.
    let body_b = build_thread(&spec, Tolerance::default()).expect("repeat build");
    assert_eq!(body_fingerprint(&body), body_fingerprint(&body_b));
}

#[test]
fn left_handed_thread_reverses_helical_twist_and_validates() {
    let right = ThreadSpec::iso_metric(8.0, 1.25, 6.0)
        .with_handedness(Handedness::Right)
        .with_lead_in_turns(0.25)
        .with_lead_out_turns(0.25);
    let left = right.clone().with_handedness(Handedness::Left);

    let b_right = build_thread(&right, Tolerance::default()).expect("right thread");
    let b_left = build_thread(&left, Tolerance::default()).expect("left thread");
    validate(&b_right).expect("right valid");
    validate(&b_left).expect("left valid");
    assert!(is_closed(&tessellate(&b_left, b_left.tolerance).unwrap()));

    // Equal enclosed volume regardless of handedness.
    let v_right = mass::volume(&b_right);
    let v_left = mass::volume(&b_left);
    assert!(
        (v_right - v_left).abs() / v_right < 1e-5,
        "right vol {v_right} vs left vol {v_left}"
    );

    // Opposite azimuthal progression: at the first full-depth crest strip (`z` increasing),
    // `dtheta/dz > 0` for right-hand and `< 0` for left-hand.
    let slope_of = |body: &Body| -> f64 {
        for surf in &body.surfaces {
            if let SurfaceDef::Nurbs(nurbs) = surf {
                let ([u0, u1], [v0, v1]) = nurbs.domain();
                let u = 0.5 * (u0 + u1);
                let p0 = cadio_kernel::nurbs::evaluate(nurbs, u, v0 + 0.2 * (v1 - v0)).0;
                let p1 = cadio_kernel::nurbs::evaluate(nurbs, u, v0 + 0.3 * (v1 - v0)).0;
                if p0.z > 1.0 && p1.z > p0.z {
                    let a0 = p0.y.atan2(p0.x);
                    let a1 = p1.y.atan2(p1.x);
                    let mut da = a1 - a0;
                    if da > std::f64::consts::PI {
                        da -= std::f64::consts::TAU;
                    }
                    if da < -std::f64::consts::PI {
                        da += std::f64::consts::TAU;
                    }
                    return da / (p1.z - p0.z);
                }
            }
        }
        panic!("missing interior NURBS patch");
    };
    assert!(
        slope_of(&b_right) > 0.0,
        "right-hand thread turns +CCW with +Z"
    );
    assert!(
        slope_of(&b_left) < 0.0,
        "left-hand thread turns -CW with +Z"
    );
}

#[test]
fn cosmetic_thread_mode_builds_exact_nominal_cylinder_with_metadata() {
    let spec = ThreadSpec::iso_metric(8.0, 1.25, 25.0).with_mode(ThreadMode::Cosmetic);
    let meta = spec.metadata().expect("metadata");
    assert_eq!(meta.designation, "M8x1.25");
    assert_eq!(meta.mode, ThreadMode::Cosmetic);
    assert!((meta.nominal_diameter_mm - 8.0).abs() < 1e-12);
    assert!((meta.pitch_mm - 1.25).abs() < 1e-12);

    let body = build_thread(&spec, Tolerance::default()).expect("cosmetic thread");
    validate(&body).expect("cosmetic valid");
    let mesh = tessellate(&body, body.tolerance).expect("cosmetic mesh");
    assert!(is_closed(&mesh));

    let expected_vol = std::f64::consts::PI * 4.0 * 4.0 * 25.0;
    assert!((mass::volume(&body) - expected_vol).abs() < 1e-4);
}

#[test]
fn zero_lead_in_and_lead_out_thread_validates_and_closes() {
    let spec = ThreadSpec::iso_metric(6.0, 1.0, 4.0)
        .with_lead_in_turns(0.0)
        .with_lead_out_turns(0.0);
    let body = build_thread(&spec, Tolerance::default()).expect("zero-runout thread");
    validate(&body).expect("valid");
    assert!(is_closed(&tessellate(&body, body.tolerance).unwrap()));
    let expected = spec.exact_volume_mm3().unwrap();
    assert!((mass::volume(&body) - expected).abs() / expected < 2e-3);
}

#[test]
fn degenerate_thread_inputs_refuse_explicitly() {
    let tol = Tolerance::default();
    let cases = [
        ThreadSpec::iso_metric(10.0, 0.0, 10.0),
        ThreadSpec::iso_metric(10.0, -1.5, 10.0),
        ThreadSpec::iso_metric(10.0, 10.0, 10.0),
        ThreadSpec::iso_metric(10.0, 9.5, 10.0), // core collapse: d1 < 0
        ThreadSpec::iso_metric(0.0, 1.0, 10.0),
        ThreadSpec::iso_metric(10.0, 1.5, 0.0),
        ThreadSpec::iso_metric(10.0, 1.5, -5.0),
        ThreadSpec::iso_metric(f64::NAN, 1.5, 10.0),
        ThreadSpec::iso_metric(10.0, f64::INFINITY, 10.0),
        ThreadSpec::iso_metric(10.0, 1.5, 10.0).with_lead_in_turns(-0.1),
        ThreadSpec::iso_metric(10.0, 1.5, 10.0).with_lead_out_turns(f64::NAN),
    ];
    for case in cases {
        let err = build_thread(&case, tol).expect_err("must refuse degenerate thread");
        assert!(
            matches!(
                err,
                KernelError::Degenerate { .. } | KernelError::Unsupported { .. }
            ),
            "unexpected error variant: {err:?}"
        );
    }
    assert!(Iso68Profile::from_metric(10.0, 9.5).is_err());
}
