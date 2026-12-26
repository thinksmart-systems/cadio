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
    evaluate_curve_d3, evaluate_surface_d3, fair_curve, fair_surface, match_surface_continuity,
    measure_surface_continuity,
};
use cadio_model::{NurbsCurve, NurbsSurface, Point3, SurfaceDef, Vector3};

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
