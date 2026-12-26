//! Integration tests for Wave 4A pure-Rust variational NURBS fairing and G1/G2/G3 surface
//! continuity matching across analytic and NURBS boundaries.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

use cadio_kernel::fairing::{
    AchievedContinuity, FairCurveOptions, FairSurfaceOptions, FairingBoundaryConstraint,
    MatchReference, MatchSurfaceRequest, SurfaceBoundarySide, SurfaceContinuityOrder,
    evaluate_curve_d3, evaluate_surface_d3, fair_body_face, fair_curve, fair_surface,
    match_body_faces, match_surface_continuity, measure_body_face_continuity,
    measure_surface_continuity,
};
use cadio_kernel::shell::sheet_body_from_surfaces;
use cadio_kernel::validate::validate;
use cadio_model::{NurbsCurve, NurbsSurface, Point3, SurfaceDef, Tolerance, Vector3};

fn clamped_uniform_knots(n: usize, degree: usize) -> Vec<f64> {
    let mut knots = vec![0.0; degree + 1];
    let internal = n - degree - 1;
    for k in 1..=internal {
        knots.push(k as f64 / (internal + 1) as f64);
    }
    knots.extend(std::iter::repeat_n(1.0, degree + 1));
    knots
}

fn greville(knots: &[f64], degree: usize) -> Vec<f64> {
    let n = knots.len() - degree - 1;
    (0..n)
        .map(|i| knots[i + 1..=i + degree].iter().sum::<f64>() / degree as f64)
        .collect()
}

fn noisy_curve(degree: usize, n: usize) -> NurbsCurve {
    let knots = clamped_uniform_knots(n, degree);
    let g = greville(&knots, degree);
    let mut control = Vec::with_capacity(n);
    for (i, &t) in g.iter().enumerate() {
        let x = t * 100.0;
        let base_y = 8.0 * (std::f64::consts::PI * t).sin();
        // High-frequency interior bump strictly away from G2-locked endpoints (0,1,2 and n-3,n-2,n-1).
        let bump = if i >= 3 && i + 3 < n {
            if i % 2 == 0 { 1.6 } else { -1.6 }
        } else {
            0.0
        };
        control.push(Point3::new(x, base_y + bump, 0.0));
    }
    NurbsCurve::new(degree, control, vec![1.0; n], knots).expect("valid noisy curve")
}

fn noisy_surface(degree: usize, n: usize) -> NurbsSurface {
    let knots = clamped_uniform_knots(n, degree);
    let g = greville(&knots, degree);
    let mut control = vec![vec![Point3::default(); n]; n];
    for (i, &u) in g.iter().enumerate() {
        for (j, &v) in g.iter().enumerate() {
            let x = u * 100.0;
            let y = v * 100.0;
            let base_z = 6.0 * (std::f64::consts::PI * u).sin() * (std::f64::consts::PI * v).sin();
            let bump = if i >= 3 && i + 3 < n && j >= 3 && j + 3 < n {
                if (i + j) % 2 == 0 { 1.8 } else { -1.8 }
            } else {
                0.0
            };
            control[i][j] = Point3::new(x, y, base_z + bump);
        }
    }
    NurbsSurface::new(
        degree,
        degree,
        control,
        vec![vec![1.0; n]; n],
        knots.clone(),
        knots,
    )
    .expect("valid noisy surface")
}

#[test]
fn fair_curve_reduces_energy_and_curvature_comb_tv_within_delta_max_with_g2_locks_and_k0_determinism()
 {
    let curve = noisy_curve(3, 11);
    let opts = FairCurveOptions::new(FairingBoundaryConstraint::G2, 0.5);
    let rep1 = fair_curve(&curve, &opts).expect("fair cubic curve");
    let rep2 = fair_curve(&curve, &opts).expect("repeat fair cubic curve");

    assert_eq!(rep1.curve, rep2.curve, "K0 bit-identical determinism");
    println!(
        "[METRIC] fair_curve(G2, delta_max=0.5): E {:.3} -> {:.3} ({:.1}% drop), max_dev={:.6}, comb_tv {:.4} -> {:.4}",
        rep1.initial_energy,
        rep1.final_energy,
        100.0 * (1.0 - rep1.final_energy / rep1.initial_energy),
        rep1.max_deviation,
        rep1.initial_curvature_tv,
        rep1.final_curvature_tv
    );
    assert!(
        rep1.final_energy < rep1.initial_energy * 0.9,
        "expected strict bending energy reduction: initial={}, final={}",
        rep1.initial_energy,
        rep1.final_energy
    );
    assert!(
        rep1.max_deviation <= 0.5 + 1e-12,
        "deviation {} exceeded delta_max 0.5",
        rep1.max_deviation
    );
    assert!(
        rep1.final_curvature_tv < rep1.initial_curvature_tv,
        "expected smoother curvature comb TV: initial={}, final={}",
        rep1.initial_curvature_tv,
        rep1.final_curvature_tv
    );

    // G2 boundary invariance at both ends within 1e-9.
    let [t0, t1] = curve.domain();
    for t in [t0, t1] {
        let orig = evaluate_curve_d3(&curve, t);
        let faired = evaluate_curve_d3(&rep1.curve, t);
        assert!(orig.point.distance(faired.point) < 1e-12);
        assert!((orig.d1 - faired.d1).length() < 1e-9);
        assert!((orig.d2 - faired.d2).length() < 1e-9);
    }

    // Quartic rational curve fairing also reduces energy and respects delta_max.
    let mut rational = noisy_curve(4, 11);
    rational.weights[5] = 1.4;
    let r_rep = fair_curve(
        &rational,
        &FairCurveOptions::new(FairingBoundaryConstraint::G1, 0.4),
    )
    .expect("fair rational quartic curve");
    assert!(r_rep.final_energy < r_rep.initial_energy);
    assert!(r_rep.max_deviation <= 0.4 + 1e-12);
}

#[test]
fn fair_surface_reduces_thin_plate_energy_and_comb_tv_within_delta_max_preserving_g1_g2_boundaries()
{
    let surface = noisy_surface(3, 9);
    let opts = FairSurfaceOptions::new(FairingBoundaryConstraint::G2, 0.5);
    let rep1 = fair_surface(&surface, &opts).expect("fair bicubic surface");
    let rep2 = fair_surface(&surface, &opts).expect("repeat fair bicubic surface");

    assert_eq!(rep1.surface, rep2.surface, "K0 bit-identical determinism");
    println!(
        "[METRIC] fair_surface(G2, delta_max=0.5): E {:.3} -> {:.3} ({:.1}% drop), max_dev={:.6}, comb_tv {:.4} -> {:.4}",
        rep1.initial_energy,
        rep1.final_energy,
        100.0 * (1.0 - rep1.final_energy / rep1.initial_energy),
        rep1.max_deviation,
        rep1.initial_curvature_tv,
        rep1.final_curvature_tv
    );
    assert!(
        rep1.final_energy < rep1.initial_energy * 0.9,
        "expected strict thin-plate energy reduction: initial={}, final={}",
        rep1.initial_energy,
        rep1.final_energy
    );
    assert!(
        rep1.max_deviation <= 0.5 + 1e-12,
        "surface deviation {} exceeded delta_max 0.5",
        rep1.max_deviation
    );
    assert!(
        rep1.final_curvature_tv < rep1.initial_curvature_tv,
        "expected smoother surface curvature comb TV: initial={}, final={}",
        rep1.initial_curvature_tv,
        rep1.final_curvature_tv
    );

    // Check G2 invariance along all four boundary edges.
    let ([u0, u1], [v0, v1]) = surface.domain();
    for s in [0.0, 0.25, 0.5, 0.75, 1.0] {
        let u = u0 + (u1 - u0) * s;
        let v = v0 + (v1 - v0) * s;
        for (uu, vv) in [(u0, v), (u1, v), (u, v0), (u, v1)] {
            let o = evaluate_surface_d3(&surface, uu, vv);
            let f = evaluate_surface_d3(&rep1.surface, uu, vv);
            assert!(o.point.distance(f.point) < 1e-12);
            assert!((o.du - f.du).length() < 1e-9);
            assert!((o.dv - f.dv).length() < 1e-9);
            assert!((o.duu - f.duu).length() < 1e-9);
            assert!((o.dvv - f.dvv).length() < 1e-9);
        }
    }

    // Also test G1 lock on a biquartic surface with rational interior weight.
    let mut biquartic = noisy_surface(4, 9);
    biquartic.weights[4][4] = 1.3;
    let r_rep = fair_surface(
        &biquartic,
        &FairSurfaceOptions::new(FairingBoundaryConstraint::G1, 0.5),
    )
    .expect("fair rational biquartic surface");
    assert!(r_rep.final_energy < r_rep.initial_energy);
    assert!(r_rep.max_deviation <= 0.5 + 1e-12);
}

#[test]
fn fairing_refuses_invalid_bounds_and_insufficient_control_points_upfront() {
    let curve = noisy_curve(3, 9);
    assert!(
        fair_curve(
            &curve,
            &FairCurveOptions::new(FairingBoundaryConstraint::C0, 0.0)
        )
        .is_err()
    );
    assert!(
        fair_curve(
            &curve,
            &FairCurveOptions::new(FairingBoundaryConstraint::C0, -1.0)
        )
        .is_err()
    );
    assert!(
        fair_curve(
            &curve,
            &FairCurveOptions::new(FairingBoundaryConstraint::C0, f64::NAN)
        )
        .is_err()
    );

    // G2 requires >= 7 control points; 6 must refuse.
    let short_curve = noisy_curve(3, 6);
    assert!(
        fair_curve(
            &short_curve,
            &FairCurveOptions::new(FairingBoundaryConstraint::G2, 0.5)
        )
        .is_err()
    );

    // Surface with 5x5 lacks free interior control points under G2 (requires 7x7).
    let short_surf = noisy_surface(3, 5);
    assert!(
        fair_surface(
            &short_surf,
            &FairSurfaceOptions::new(FairingBoundaryConstraint::G2, 0.5)
        )
        .is_err()
    );
    assert!(
        fair_surface(
            &noisy_surface(3, 9),
            &FairSurfaceOptions::new(FairingBoundaryConstraint::C0, 0.0)
        )
        .is_err()
    );

    // Unclamped knot vectors must be refused upfront so boundary locks and Bézier extraction stay exact.
    let unclamped_curve = NurbsCurve::new(
        3,
        vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 2.0, 0.0),
            Point3::new(2.0, -1.0, 0.0),
            Point3::new(3.0, 1.0, 0.0),
            Point3::new(4.0, 0.0, 0.0),
        ],
        vec![1.0; 5],
        vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0],
    )
    .expect("valid unclamped curve");
    assert!(
        fair_curve(
            &unclamped_curve,
            &FairCurveOptions::new(FairingBoundaryConstraint::C0, 0.2)
        )
        .is_err()
    );

    let mut unclamped_surf = noisy_surface(3, 5);
    unclamped_surf.knots_u = vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0];
    assert!(
        fair_surface(
            &unclamped_surf,
            &FairSurfaceOptions::new(FairingBoundaryConstraint::C0, 0.2)
        )
        .is_err()
    );
}

#[test]
fn match_surface_achieves_g1_g2_g3_across_analytic_cylinder_and_plane_boundaries() {
    // Analytic cylinder of radius 20 centered at origin, axis +Z.
    // Boundary curve at angle u_cyl = 0 -> x = 20, y = 0, z in [0, 30]; outward normal = +X,
    // circumferential tangent = +Y.
    let radius = 20.0;
    let cyl = SurfaceDef::cylinder(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        radius,
    );

    // Target transition patch starting on the cylinder at (20, 0, z) and initially tilted away
    // (kinked normal + wrong curvature + wrong curvature derivative).
    let nu = 5usize;
    let nv = 4usize;
    let mut ctrl = vec![vec![Point3::default(); nv]; nu];
    for i in 0..nu {
        let u = i as f64 / (nu - 1) as f64;
        for j in 0..nv {
            let v = j as f64 / (nv - 1) as f64;
            let z = v * 30.0;
            // Deliberately kinked in x and curved wrong in y:
            let y = u * 16.0;
            let x = radius + 4.0 * u - 1.5 * u * u + 2.0 * u * u * u;
            ctrl[i][j] = Point3::new(x, y, z);
        }
    }
    let target = NurbsSurface::new(
        4,
        3,
        ctrl,
        vec![vec![1.0; nv]; nu],
        clamped_uniform_knots(nu, 4),
        clamped_uniform_knots(nv, 3),
    )
    .expect("valid target patch");

    // Pre-match continuity must fail G1.
    let before = measure_surface_continuity(
        &target,
        SurfaceBoundarySide::LowU,
        &MatchReference::Analytic(cyl.clone()),
        17,
    )
    .expect("measure before");
    assert!(
        before.max_g1_angle_deg > 5.0,
        "initial patch should be kinked: {} deg",
        before.max_g1_angle_deg
    );

    for order in [
        SurfaceContinuityOrder::G1,
        SurfaceContinuityOrder::G2,
        SurfaceContinuityOrder::G3,
    ] {
        let matched = match_surface_continuity(
            &target,
            &MatchSurfaceRequest {
                target_side: SurfaceBoundarySide::LowU,
                reference: MatchReference::Analytic(cyl.clone()),
                order,
                preserve_opposite: FairingBoundaryConstraint::C0,
                c0_tolerance: 1e-3,
            },
        )
        .expect("match cylinder boundary");

        assert!(
            matched.report.max_position_gap <= 1e-6,
            "order {:?} gap={}",
            order,
            matched.report.max_position_gap
        );
        assert!(
            matched.report.max_g1_angle_deg <= 0.5,
            "order {:?} g1={}",
            order,
            matched.report.max_g1_angle_deg
        );
        if order >= SurfaceContinuityOrder::G2 {
            assert!(
                matched.report.max_g2_rel_curvature_err <= 0.01,
                "order {:?} g2_rel={}",
                order,
                matched.report.max_g2_rel_curvature_err
            );
        }
        if order >= SurfaceContinuityOrder::G3 {
            println!(
                "[METRIC] match_surface(cylinder, G3): gap={:.2e}, g1={:.6} deg, g2_rel={:.6}, g3_abs={:.2e}",
                matched.report.max_position_gap,
                matched.report.max_g1_angle_deg,
                matched.report.max_g2_rel_curvature_err,
                matched.report.max_g3_abs_derivative_err
            );
            assert_eq!(matched.report.achieved_order, AchievedContinuity::G3);
            assert!(
                matched.report.max_g3_abs_derivative_err <= 1e-4,
                "cylinder d(kappa)/ds is 0; got abs err {}",
                matched.report.max_g3_abs_derivative_err
            );
        }
    }

    // Analytic plane match (z = 0) at G3.
    let plane = SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0));
    let mut plane_ctrl = vec![vec![Point3::default(); 4]; 5];
    for i in 0..5 {
        let u = i as f64 / 4.0;
        for j in 0..4 {
            let v = j as f64 / 3.0;
            plane_ctrl[i][j] =
                Point3::new(u * 20.0, v * 20.0, 3.0 * u + 2.0 * u * u + 4.0 * u * u * u);
        }
    }
    let plane_target = NurbsSurface::new(
        4,
        3,
        plane_ctrl,
        vec![vec![1.0; 4]; 5],
        clamped_uniform_knots(5, 4),
        clamped_uniform_knots(4, 3),
    )
    .expect("valid plane target");
    let matched_plane = match_surface_continuity(
        &plane_target,
        &MatchSurfaceRequest {
            target_side: SurfaceBoundarySide::LowU,
            reference: MatchReference::Analytic(plane),
            order: SurfaceContinuityOrder::G3,
            preserve_opposite: FairingBoundaryConstraint::C0,
            c0_tolerance: 1e-3,
        },
    )
    .expect("G3 plane match");
    assert_eq!(matched_plane.report.achieved_order, AchievedContinuity::G3);
    assert!(matched_plane.report.max_g1_angle_deg <= 1e-6);
    assert!(matched_plane.report.max_g2_abs_curvature_err <= 1e-6);
    assert!(matched_plane.report.max_g3_abs_derivative_err <= 1e-6);
}

#[test]
fn match_surface_achieves_g3_across_curved_nurbs_join_with_nonzero_curvature_derivative() {
    // Reference NURBS patch with non-zero curvature AND non-zero curvature derivative d(kappa)/ds
    // along u = 1: z(u, v) = 3 * u^2 + 4 * u^3 + 1.5 * v^2 on u in [-1, 0] mapped to [0, 1].
    let poly_z_ref = |x: f64, y: f64| 0.02 * x * x + 0.002 * x * x * x + 0.01 * y * y;

    // Build exact quartic NURBS reference surface on x in [-20, 0], y in [0, 20].
    let build_patch = |x0: f64, x1: f64, z_fn: &dyn Fn(f64, f64) -> f64| -> NurbsSurface {
        // Fit exact biquartic patch by sampling Bernstein/polynomial values on Greville points ->
        // simpler: exact Bezier control net of degree (4, 3) on [x0, x1] x [0, 20] by evaluating
        // polynomial in power basis and converting, OR evaluate a smooth cubic/quartic control net.
        let mut ctrl = vec![vec![Point3::default(); 4]; 5];
        for i in 0..5 {
            let u = i as f64 / 4.0;
            let x = x0 + (x1 - x0) * u;
            for j in 0..4 {
                let v = j as f64 / 3.0;
                let y = v * 20.0;
                ctrl[i][j] = Point3::new(x, y, z_fn(x, y));
            }
        }
        NurbsSurface::new(
            4,
            3,
            ctrl,
            vec![vec![1.0; 4]; 5],
            clamped_uniform_knots(5, 4),
            clamped_uniform_knots(4, 3),
        )
        .expect("patch")
    };

    let reference_patch = build_patch(-20.0, 0.0, &poly_z_ref);

    // Build kinked target patch on x in [0, 20], y in [0, 20] sharing exact C0 seam at x = 0.
    let mut target_ctrl = vec![vec![Point3::default(); 4]; 5];
    for j in 0..4 {
        target_ctrl[0][j] = reference_patch.control[4][j];
        let y = target_ctrl[0][j].y;
        let z0 = target_ctrl[0][j].z;
        for i in 1..5 {
            let x = 20.0 * (i as f64 / 4.0);
            // Deliberately kinked slope, wrong curvature, and wrong 3rd derivative:
            let z = z0 + 0.35 * x - 0.05 * x * x + 0.005 * x * x * x + 0.002 * y;
            target_ctrl[i][j] = Point3::new(x, y, z);
        }
    }
    let target_patch = NurbsSurface::new(
        4,
        3,
        target_ctrl,
        vec![vec![1.0; 4]; 5],
        clamped_uniform_knots(5, 4),
        clamped_uniform_knots(4, 3),
    )
    .expect("target patch");

    let reference = MatchReference::Nurbs {
        surface: reference_patch,
        side: SurfaceBoundarySide::HighU,
    };

    let before =
        measure_surface_continuity(&target_patch, SurfaceBoundarySide::LowU, &reference, 17)
            .expect("measure before");
    assert!(before.max_g1_angle_deg > 10.0);

    let matched = match_surface_continuity(
        &target_patch,
        &MatchSurfaceRequest {
            target_side: SurfaceBoundarySide::LowU,
            reference,
            order: SurfaceContinuityOrder::G3,
            preserve_opposite: FairingBoundaryConstraint::C0,
            c0_tolerance: 1e-3,
        },
    )
    .expect("G3 NURBS join match");

    println!(
        "[METRIC] match_surface(curved_nurbs, G3): pre_g1={:.2} deg -> gap={:.2e}, g1={:.6} deg, g2_rel={:.6}, g3_rel={:.6}",
        before.max_g1_angle_deg,
        matched.report.max_position_gap,
        matched.report.max_g1_angle_deg,
        matched.report.max_g2_rel_curvature_err,
        matched.report.max_g3_rel_derivative_err
    );
    assert_eq!(matched.report.achieved_order, AchievedContinuity::G3);
    assert!(matched.report.max_position_gap <= 1e-6);
    assert!(
        matched.report.max_g1_angle_deg <= 0.5,
        "g1={} deg",
        matched.report.max_g1_angle_deg
    );
    assert!(
        matched.report.max_g2_rel_curvature_err <= 0.01,
        "g2_rel={}",
        matched.report.max_g2_rel_curvature_err
    );
    assert!(
        matched.report.max_g3_rel_derivative_err <= 0.02,
        "g3_rel={}",
        matched.report.max_g3_rel_derivative_err
    );

    // Opposite side (HighU) remained C0-locked to original control row.
    let nu_m = matched.surface.control.len();
    assert_eq!(
        matched.surface.control[nu_m - 1].first().copied(),
        target_patch.control[4].first().copied()
    );
}

#[test]
fn match_surface_refuses_disconnected_and_collapsed_boundaries() {
    let plane = SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0));
    // Separated by 5 mm along Z -> exceeds c0_tolerance = 1e-3.
    let mut disconnected = noisy_surface(3, 5);
    for row in &mut disconnected.control {
        for pt in row {
            pt.z += 5.0;
        }
    }
    assert!(
        match_surface_continuity(
            &disconnected,
            &MatchSurfaceRequest {
                target_side: SurfaceBoundarySide::LowU,
                reference: MatchReference::Analytic(plane.clone()),
                order: SurfaceContinuityOrder::G2,
                preserve_opposite: FairingBoundaryConstraint::C0,
                c0_tolerance: 1e-3,
            },
        )
        .is_err()
    );

    // Collapsed zero-length boundary edge at LowU.
    let mut collapsed = noisy_surface(3, 5);
    for j in 0..5 {
        collapsed.control[0][j] = Point3::new(0.0, 0.0, 0.0);
    }
    assert!(
        match_surface_continuity(
            &collapsed,
            &MatchSurfaceRequest {
                target_side: SurfaceBoundarySide::LowU,
                reference: MatchReference::Analytic(plane),
                order: SurfaceContinuityOrder::G1,
                preserve_opposite: FairingBoundaryConstraint::C0,
                c0_tolerance: 1e-3,
            },
        )
        .is_err()
    );
}

#[test]
fn fair_curve_and_surface_enforce_certified_delta_max_between_sample_stations() {
    // Regression: sharp cubic Bezier whose true continuous peak occurs away from coarse samples.
    let curve = NurbsCurve::new(
        3,
        vec![
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 10.0, 0.0),
            Point3::new(2.0, 0.0, 0.0),
            Point3::new(3.0, 0.0, 0.0),
        ],
        vec![1.0; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .expect("cubic bezier");
    let delta_max = 0.1;
    let rep = fair_curve(
        &curve,
        &FairCurveOptions::new(FairingBoundaryConstraint::C0, delta_max),
    )
    .expect("fair sharp cubic bezier");
    assert!(rep.final_energy < rep.initial_energy);
    assert!(
        rep.max_deviation <= delta_max,
        "certified max_deviation {} exceeded {}",
        rep.max_deviation,
        delta_max
    );
    let mut dense_max = 0.0_f64;
    for k in 0..=1000 {
        let t = k as f64 / 1000.0;
        dense_max = dense_max.max(curve.point_at(t).distance(rep.curve.point_at(t)));
    }
    assert!(
        dense_max <= delta_max,
        "dense curve deviation {dense_max} exceeded delta_max {delta_max}"
    );
    assert!(
        dense_max <= rep.max_deviation + 1e-12,
        "reported bound {} was below dense evaluated deviation {dense_max}",
        rep.max_deviation
    );

    // Surface regression: sharp off-center interior spike on a single bicubic patch.
    let mut ctrl = vec![vec![Point3::default(); 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            let z = if i == 1 && j == 1 { 10.0 } else { 0.0 };
            ctrl[i][j] = Point3::new(i as f64, j as f64, z);
        }
    }
    let surf = NurbsSurface::new(
        3,
        3,
        ctrl,
        vec![vec![1.0; 4]; 4],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .expect("sharp bicubic patch");
    let srep = fair_surface(
        &surf,
        &FairSurfaceOptions::new(FairingBoundaryConstraint::C0, delta_max),
    )
    .expect("fair sharp bicubic patch");
    assert!(srep.final_energy < srep.initial_energy);
    assert!(
        srep.max_deviation <= delta_max,
        "certified surface max_deviation {} exceeded {}",
        srep.max_deviation,
        delta_max
    );
    let mut surf_dense_max = 0.0_f64;
    for iu in 0..=100 {
        let u = iu as f64 / 100.0;
        for iv in 0..=100 {
            let v = iv as f64 / 100.0;
            let p0 = cadio_kernel::nurbs::evaluate(&surf, u, v).0;
            let p1 = cadio_kernel::nurbs::evaluate(&srep.surface, u, v).0;
            surf_dense_max = surf_dense_max.max(p0.distance(p1));
        }
    }
    assert!(
        surf_dense_max <= delta_max,
        "dense surface deviation {surf_dense_max} exceeded delta_max {delta_max}"
    );
    assert!(
        surf_dense_max <= srep.max_deviation + 1e-12,
        "reported surface bound {} was below dense evaluated deviation {surf_dense_max}",
        srep.max_deviation
    );
}

#[test]
fn match_body_faces_snaps_corner_vertices_within_c0_tol_and_enforces_1e_6_g0_threshold() {
    let plane = SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0));

    // Gap of 5e-5 mm exceeds OpenSpec C0 threshold (1e-6 mm) -> g0_pass must be false.
    let mut gap_ctrl = vec![vec![Point3::default(); 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            gap_ctrl[i][j] = Point3::new(i as f64 * 5.0, j as f64 * 5.0, 5e-5);
        }
    }
    let gap_surf = NurbsSurface::new(
        3,
        3,
        gap_ctrl,
        vec![vec![1.0; 4]; 4],
        clamped_uniform_knots(4, 3),
        clamped_uniform_knots(4, 3),
    )
    .expect("gap surf");
    let gap_report = measure_surface_continuity(
        &gap_surf,
        SurfaceBoundarySide::LowU,
        &MatchReference::Analytic(plane.clone()),
        11,
    )
    .expect("measure 5e-5 gap");
    assert!(
        !gap_report.g0_pass,
        "5e-5 mm gap must fail 1e-6 mm G0 threshold"
    );
    assert_eq!(gap_report.achieved_order, AchievedContinuity::None);

    // Single-face NURBS sheet offset by 1e-4 mm (> body tolerance 1e-7, <= c0_tolerance 1e-3):
    // match_body_faces must snap corner vertices & boundary curves cleanly and pass validate().
    let mut off_ctrl = vec![vec![Point3::default(); 4]; 5];
    for i in 0..5 {
        let u = i as f64 / 4.0;
        for j in 0..4 {
            let v = j as f64 / 3.0;
            off_ctrl[i][j] = Point3::new(
                u * 20.0,
                v * 20.0,
                1e-4 + 3.0 * u + 2.0 * u * u + 1.5 * u * u * u,
            );
        }
    }
    let off_surf = NurbsSurface::new(
        4,
        3,
        off_ctrl,
        vec![vec![1.0; 4]; 5],
        clamped_uniform_knots(5, 4),
        clamped_uniform_knots(4, 3),
    )
    .expect("offset sheet surface");
    let sheet = sheet_body_from_surfaces(&[off_surf], Tolerance::default()).expect("sheet body");
    let (matched_body, report) = match_body_faces(
        &sheet,
        0,
        None,
        None,
        Some(SurfaceBoundarySide::LowU),
        Some(MatchReference::Analytic(plane)),
        SurfaceContinuityOrder::G2,
        FairingBoundaryConstraint::C0,
        1e-3,
    )
    .expect("match_body_faces must succeed when snapping 1e-4 offset within c0_tolerance");
    validate(&matched_body).expect("snapped body must pass validate() with updated vertices");
    assert!(report.g0_pass && report.g1_pass && report.g2_pass);
    assert!(report.max_position_gap <= 1e-6);

    // Symmetric cross-body observation: (Analytic face A, NURBS face B).
    let rect = cadio_model::Profile::rectangle(20.0, 20.0);
    let block = cadio_kernel::extrude(
        &rect,
        cadio_kernel::Limit::offset(5.0),
        cadio_kernel::Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("block")
    .translated([0.0, 0.0, -5.0]);
    let top_plane_face = block.shells[0]
        .faces
        .iter()
        .find(|f| {
            matches!(
                block.surface(f.surface),
                Some(SurfaceDef::Plane { origin, normal })
                    if origin.z.abs() < 1e-6 && normal.z.abs() > 0.9
            )
        })
        .expect("z=0 plane face on block");
    let nurbs_face = &matched_body.shells[0].faces[0];
    let sym = measure_body_face_continuity(&block, top_plane_face, &matched_body, nurbs_face, 11)
        .expect("symmetric (Analytic, Nurbs) measure_body_face_continuity must succeed");
    assert!(sym.g0_pass && sym.g1_pass && sym.g2_pass);

    // Two-face genuinely stitched NURBS sheet (7 edges, shared seam at y = 20) offset by 1e-4 mm:
    // snapping face 0's LowU onto z=0 moves a shared corner vertex incident to face 1's LowU edge;
    // both faces & incident edges must stay watertight and pass validate().
    let build_offset_patch = |y0: f64, y1: f64| -> NurbsSurface {
        let mut ctrl = vec![vec![Point3::default(); 4]; 5];
        for i in 0..5 {
            let u = i as f64 / 4.0;
            for j in 0..4 {
                let v = j as f64 / 3.0;
                ctrl[i][j] =
                    Point3::new(u * 20.0, y0 + (y1 - y0) * v, 1e-4 + 2.0 * u + 1.0 * u * u);
            }
        }
        NurbsSurface::new(
            4,
            3,
            ctrl,
            vec![vec![1.0; 4]; 5],
            clamped_uniform_knots(5, 4),
            clamped_uniform_knots(4, 3),
        )
        .expect("patch")
    };
    let two_sheet = stitched_two_face_sheet(
        &build_offset_patch(0.0, 20.0),
        &build_offset_patch(20.0, 40.0),
        Tolerance::default(),
    );
    assert_eq!(
        two_sheet.edges.len(),
        7,
        "stitched 2-face sheet has 7 edges"
    );
    validate(&two_sheet).expect("initial stitched 2-face sheet must validate");
    let (two_matched, two_rep) = match_body_faces(
        &two_sheet,
        0,
        None,
        None,
        Some(SurfaceBoundarySide::LowU),
        Some(MatchReference::Analytic(SurfaceDef::plane(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
        ))),
        SurfaceContinuityOrder::G2,
        FairingBoundaryConstraint::C0,
        1e-3,
    )
    .expect("two-face stitched corner snap must succeed");
    validate(&two_matched).expect("two-face stitched sheet must pass validate() after corner snap");
    assert!(two_rep.g0_pass && two_rep.g1_pass && two_rep.g2_pass);
}

/// Build a genuinely stitched 2-face NURBS sheet (6 vertices, 7 edges, 1 shared canonical seam)
/// where face 0's `HighV` edge coincides with face 1's `LowV` edge.
fn stitched_two_face_sheet(
    s0: &NurbsSurface,
    s1: &NurbsSurface,
    tolerance: Tolerance,
) -> cadio_model::Body {
    use cadio_model::{
        Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Edge, Face, Loop, PCurve, Point2,
        Sense, Shell, SurfaceRef, Vertex,
    };

    let extract_u = |s: &NurbsSurface, j: usize| -> CurveDef {
        let nu = s.control.len();
        CurveDef::Nurbs(
            NurbsCurve::new(
                s.degree_u,
                (0..nu).map(|i| s.control[i][j]).collect(),
                (0..nu).map(|i| s.weights[i][j]).collect(),
                s.knots_u.clone(),
            )
            .expect("u boundary curve"),
        )
    };
    let extract_v = |s: &NurbsSurface, i: usize| -> CurveDef {
        CurveDef::Nurbs(
            NurbsCurve::new(
                s.degree_v,
                s.control[i].clone(),
                s.weights[i].clone(),
                s.knots_v.clone(),
            )
            .expect("v boundary curve"),
        )
    };

    let mut b = Builder::new();
    let (v00, v10, v01, v11, v02, v12) = (b.id(), b.id(), b.id(), b.id(), b.id(), b.id());
    let vertices = vec![
        Vertex {
            id: v00,
            point: cadio_kernel::nurbs::evaluate(s0, 0.0, 0.0).0,
            tolerance,
        },
        Vertex {
            id: v10,
            point: cadio_kernel::nurbs::evaluate(s0, 1.0, 0.0).0,
            tolerance,
        },
        Vertex {
            id: v01,
            point: cadio_kernel::nurbs::evaluate(s0, 0.0, 1.0).0,
            tolerance,
        },
        Vertex {
            id: v11,
            point: cadio_kernel::nurbs::evaluate(s0, 1.0, 1.0).0,
            tolerance,
        },
        Vertex {
            id: v02,
            point: cadio_kernel::nurbs::evaluate(s1, 0.0, 1.0).0,
            tolerance,
        },
        Vertex {
            id: v12,
            point: cadio_kernel::nurbs::evaluate(s1, 1.0, 1.0).0,
            tolerance,
        },
    ];

    let nu0 = s0.control.len();
    let nv0 = s0.control[0].len();
    let nu1 = s1.control.len();
    let nv1 = s1.control[0].len();
    let curves = vec![
        extract_u(s0, 0),       // 0: v00 -> v10 (f0 LowV)
        extract_v(s0, nu0 - 1), // 1: v10 -> v11 (f0 HighU)
        extract_u(s0, nv0 - 1), // 2: v01 -> v11 (shared: f0 HighV / f1 LowV)
        extract_v(s0, 0),       // 3: v00 -> v01 (f0 LowU)
        extract_v(s1, nu1 - 1), // 4: v11 -> v12 (f1 HighU)
        extract_u(s1, nv1 - 1), // 5: v02 -> v12 (f1 HighV)
        extract_v(s1, 0),       // 6: v01 -> v02 (f1 LowU)
    ];

    let e_ids: [cadio_model::EntityId; 7] = std::array::from_fn(|_| b.id());
    let pairs = [
        [v00, v10],
        [v10, v11],
        [v01, v11],
        [v00, v01],
        [v11, v12],
        [v02, v12],
        [v01, v02],
    ];
    let edges: Vec<Edge> = (0..7)
        .map(|k| Edge {
            id: e_ids[k],
            curve: CurveRef(k),
            vertices: pairs[k],
            tolerance,
        })
        .collect();

    let pc = |ax: f64, ay: f64, bx: f64, by: f64| {
        Some(PCurve::Line2 {
            from: Point2::new(ax, ay),
            to: Point2::new(bx, by),
        })
    };
    let f0 = Face {
        id: b.id(),
        surface: SurfaceRef(0),
        domain: None,
        loops: vec![Loop {
            coedges: vec![
                Coedge {
                    edge: e_ids[0],
                    sense: Sense::Forward,
                    pcurve: pc(0.0, 0.0, 1.0, 0.0),
                },
                Coedge {
                    edge: e_ids[1],
                    sense: Sense::Forward,
                    pcurve: pc(1.0, 0.0, 1.0, 1.0),
                },
                Coedge {
                    edge: e_ids[2],
                    sense: Sense::Reversed,
                    pcurve: pc(0.0, 1.0, 1.0, 1.0),
                },
                Coedge {
                    edge: e_ids[3],
                    sense: Sense::Reversed,
                    pcurve: pc(0.0, 0.0, 0.0, 1.0),
                },
            ],
            internal: false,
            split: None,
        }],
        sense: Sense::Forward,
        tolerance,
    };
    let f1 = Face {
        id: b.id(),
        surface: SurfaceRef(1),
        domain: None,
        loops: vec![Loop {
            coedges: vec![
                Coedge {
                    edge: e_ids[2],
                    sense: Sense::Forward,
                    pcurve: pc(0.0, 0.0, 1.0, 0.0),
                },
                Coedge {
                    edge: e_ids[4],
                    sense: Sense::Forward,
                    pcurve: pc(1.0, 0.0, 1.0, 1.0),
                },
                Coedge {
                    edge: e_ids[5],
                    sense: Sense::Reversed,
                    pcurve: pc(0.0, 1.0, 1.0, 1.0),
                },
                Coedge {
                    edge: e_ids[6],
                    sense: Sense::Reversed,
                    pcurve: pc(0.0, 0.0, 0.0, 1.0),
                },
            ],
            internal: false,
            split: None,
        }],
        sense: Sense::Forward,
        tolerance,
    };

    Body {
        id: b.id(),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell {
            faces: vec![f0, f1],
            boundary: None,
        }],
        edges,
        vertices,
        surfaces: vec![
            SurfaceDef::Nurbs(Box::new(s0.clone())),
            SurfaceDef::Nurbs(Box::new(s1.clone())),
        ],
        curves,
        tolerance,
    }
}

#[test]
fn fair_body_face_free_refuses_trimmed_and_holed_sheets_while_rebuilding_untrimmed_sheets() {
    let surf = noisy_surface(3, 5);
    let untrimmed =
        sheet_body_from_surfaces(std::slice::from_ref(&surf), Tolerance::default()).expect("sheet");

    // 1. Untrimmed single-face sheet succeeds under boundary == Free and passes validate().
    let (rebuilt, rep) = fair_body_face(
        &untrimmed,
        0,
        &FairSurfaceOptions::new(FairingBoundaryConstraint::Free, 0.5),
    )
    .expect("untrimmed sheet free fairing must succeed");
    validate(&rebuilt).expect("rebuilt untrimmed sheet must validate");
    assert!(rep.final_energy <= rep.initial_energy);

    // 2. Single-face sheet with a trimmed sub-domain outer loop must refuse under boundary == Free.
    let mut sub_trimmed = untrimmed.clone();
    sub_trimmed.shells[0].faces[0].domain = Some(cadio_model::Domain::new(0.2, 0.8, 0.2, 0.8));
    assert!(
        fair_body_face(
            &sub_trimmed,
            0,
            &FairSurfaceOptions::new(FairingBoundaryConstraint::Free, 0.5),
        )
        .is_err(),
        "sub-domain trimmed sheet must refuse under free fairing"
    );

    // 3. Single-face sheet with an internal hole loop must refuse under boundary == Free.
    let mut holed = untrimmed.clone();
    let mut hole_loop = holed.shells[0].faces[0].loops[0].clone();
    hole_loop.internal = true;
    holed.shells[0].faces[0].loops.push(hole_loop);
    assert!(
        fair_body_face(
            &holed,
            0,
            &FairSurfaceOptions::new(FairingBoundaryConstraint::Free, 0.5),
        )
        .is_err(),
        "holed single-face NURBS sheet must refuse under free fairing"
    );

    // 4. Single-face sheet whose outer loop pcurves are trimmed inside the carrier domain must refuse.
    let mut pcurve_trimmed = untrimmed;
    if let Some(pc) = pcurve_trimmed.shells[0].faces[0].loops[0].coedges[0]
        .pcurve
        .as_mut()
    {
        *pc = cadio_model::PCurve::Line2 {
            from: cadio_model::Point2::new(0.1, 0.1),
            to: cadio_model::Point2::new(0.1, 0.9),
        };
    }
    assert!(
        fair_body_face(
            &pcurve_trimmed,
            0,
            &FairSurfaceOptions::new(FairingBoundaryConstraint::Free, 0.5),
        )
        .is_err(),
        "pcurve-trimmed sheet must refuse under free fairing"
    );
}

#[test]
fn match_body_faces_conforms_rational_adjacent_boundary_in_homogeneous_coordinates() {
    // Two stitched NURBS patches sharing y = 20 (face 0 HighV == face 1 LowV). Face 1 has
    // non-unit rational weights `[1, 2, 1, 1]` along U plus an extra interior knot at u = 0.5,
    // while face 0 is polynomial (`[1, 1, 1, 1]`) and gets matched along LowU to z = 0.
    // Conforming face 1's LowV boundary in exact homogeneous coordinates `(w*P, w)` must match
    // knot multiplicities and weights so `validate()` (`Sync3d2d`) passes with `< 1e-12` seam sync.
    let build_patch = |y0: f64, y1: f64, u_weights: [f64; 4], kink_z: f64| -> NurbsSurface {
        let mut ctrl = vec![vec![Point3::default(); 4]; 4];
        let mut weights = vec![vec![1.0; 4]; 4];
        for i in 0..4 {
            let u = i as f64 / 3.0;
            for j in 0..4 {
                let v = j as f64 / 3.0;
                let z = kink_z * u * (1.0 + 0.5 * u);
                ctrl[i][j] = Point3::new(u * 20.0, y0 + (y1 - y0) * v, z);
                weights[i][j] = u_weights[i];
            }
        }
        NurbsSurface::new(
            3,
            3,
            ctrl,
            weights,
            clamped_uniform_knots(4, 3),
            clamped_uniform_knots(4, 3),
        )
        .expect("rational patch")
    };

    let face0_init = build_patch(0.0, 20.0, [1.0, 2.0, 1.0, 1.0], 2.0);
    let mut face1_init = build_patch(20.0, 40.0, [1.0, 2.0, 1.0, 1.0], 2.0);
    face1_init = cadio_kernel::nurbs_ops::insert_surface_knot_u(&face1_init, 0.5, 1)
        .expect("insert interior knot on face 1");
    let mut sheet = stitched_two_face_sheet(&face0_init, &face1_init, Tolerance::default());
    assert_eq!(sheet.edges.len(), 7, "must have a single shared seam edge");
    assert_eq!(sheet.faces_of_edge(sheet.edges[2].id).len(), 2);
    validate(&sheet).expect("initial stitched rational sheet must validate");

    // Give face 0 unit polynomial weights `[1, 1, 1, 1]` so matching face 0 on LowU emits a
    // polynomial HighV shared edge while face 1 still holds rational weights `[1, 2, 1, 1]` + extra knot.
    let face0_poly = build_patch(0.0, 20.0, [1.0, 1.0, 1.0, 1.0], 2.0);
    let f0_sref = sheet.shells[0].faces[0].surface.0;
    sheet.surfaces[f0_sref] = SurfaceDef::Nurbs(Box::new(face0_poly));

    let plane = SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0));
    let (matched, report) = match_body_faces(
        &sheet,
        0,
        None,
        None,
        Some(SurfaceBoundarySide::LowU),
        Some(MatchReference::Analytic(plane)),
        SurfaceContinuityOrder::G2,
        FairingBoundaryConstraint::C0,
        1e-3,
    )
    .expect("rational multi-face match_body_faces must conform homogeneous boundary cleanly");
    validate(&matched).expect("matched rational two-face sheet must pass validate() (Sync3d2d)");
    assert!(report.g0_pass && report.g1_pass && report.g2_pass);

    let SurfaceDef::Nurbs(ref s0) = matched.surfaces[matched.shells[0].faces[0].surface.0] else {
        panic!("expected NURBS face 0");
    };
    let SurfaceDef::Nurbs(ref s1) = matched.surfaces[matched.shells[0].faces[1].surface.0] else {
        panic!("expected NURBS face 1");
    };
    for k in 0..=100 {
        let u = k as f64 / 100.0;
        let p0 = cadio_kernel::nurbs::evaluate(s0, u, 1.0).0;
        let p1 = cadio_kernel::nurbs::evaluate(s1, u, 0.0).0;
        assert!(
            p0.distance(p1) < 1e-12,
            "rational boundary drifted at u={u}: dist={}",
            p0.distance(p1)
        );
    }
}

#[test]
fn match_surface_continuity_rejects_unclamped_target_and_reference_knots() {
    // Exact unclamped surface (degrees (3, 1), P[i][j] = (i - 1, j, 0), knots_u = [-3..=4],
    // knots_v = [0, 0, 1, 1]) accepted by `NurbsSurface::validate` but unsafe for endpoint-row
    // continuity matching because leaving the trailing control rows untouched moves the opposite
    // boundary when rows 0/1 shift.
    let unclamped_ctrl: Vec<Vec<Point3>> = (0..4)
        .map(|i| {
            (0..2)
                .map(|j| Point3::new(i as f64 - 1.0, j as f64, 0.0))
                .collect()
        })
        .collect();
    let unclamped = NurbsSurface::new(
        3,
        1,
        unclamped_ctrl,
        vec![vec![1.0; 2]; 4],
        vec![-3.0, -2.0, -1.0, 0.0, 1.0, 2.0, 3.0, 4.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("unclamped surface passes raw NURBS validation");

    let plane = SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0));
    let err = match_surface_continuity(
        &unclamped,
        &MatchSurfaceRequest {
            target_side: SurfaceBoundarySide::LowU,
            reference: MatchReference::Analytic(plane.clone()),
            order: SurfaceContinuityOrder::G1,
            preserve_opposite: FairingBoundaryConstraint::C0,
            c0_tolerance: 1e-3,
        },
    )
    .expect_err("match_surface_continuity must refuse unclamped target knots upfront");
    assert!(
        err.to_string().contains("clamped"),
        "expected clamped-knot refusal error, got: {err}"
    );

    // Also refuse unclamped `MatchReference::Nurbs` upfront.
    let clamped_ctrl: Vec<Vec<Point3>> = (0..4)
        .map(|i| {
            (0..2)
                .map(|j| Point3::new(i as f64 / 3.0, j as f64, 0.0))
                .collect()
        })
        .collect();
    let clamped = NurbsSurface::new(
        3,
        1,
        clamped_ctrl,
        vec![vec![1.0; 2]; 4],
        clamped_uniform_knots(4, 3),
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("clamped planar patch");
    let ref_err = match_surface_continuity(
        &clamped,
        &MatchSurfaceRequest {
            target_side: SurfaceBoundarySide::LowU,
            reference: MatchReference::Nurbs {
                surface: unclamped.clone(),
                side: SurfaceBoundarySide::LowU,
            },
            order: SurfaceContinuityOrder::G1,
            preserve_opposite: FairingBoundaryConstraint::C0,
            c0_tolerance: 1e-3,
        },
    )
    .expect_err("match_surface_continuity must refuse unclamped reference NURBS knots upfront");
    assert!(
        ref_err.to_string().contains("clamped"),
        "expected clamped-knot refusal on reference, got: {ref_err}"
    );

    // Read-only `measure_surface_continuity` on HighU of an unclamped surface still evaluates
    // cleanly without corrupting exterior knots during `reverse_u`.
    let obs = measure_surface_continuity(
        &unclamped,
        SurfaceBoundarySide::HighU,
        &MatchReference::Analytic(plane),
        9,
    )
    .expect("read-only continuity observation on HighU of unclamped planar surface must succeed");
    assert_eq!(obs.achieved_order, AchievedContinuity::G3);
    assert!(obs.max_position_gap <= 1e-12);
}
