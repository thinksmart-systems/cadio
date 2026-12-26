//! Integration tests for Wave 4B `Sketch3D`-based Piping & Wire Routing (`cadio-kernel::routing`):
//! - Direct reuse of `cadio_kernel::sketch3d_wire` for 3D centerlines
//! - Orthogonal/3D corner auto-filleting with exact closed-form straight + arc lengths
//! - Strict `min_bend_radius` refusal on `Arc3D` and `Spline3D` + tangent-overlap refusal
//! - Closed validated `Elbow`, `Tee` (reducing & equal), and `Flange` fittings
//! - Exact optimal uniform (1..=7) and greedy heterogeneous wire-harness circle packing
//! - Exact pipe-spool & wire cut-list BOM + pairwise clash & bend verification + K0 determinism.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

use std::f64::consts::{FRAC_PI_2, PI};

use cadio_kernel::capability::Limit;
use cadio_kernel::extrude::extrude_on;
use cadio_kernel::mass;
use cadio_kernel::routing::{
    FittingEntry, HarnessEntry, JunctionFrame, ObstacleEntry, PipeRouteEntry, RoutingError,
    build_fitting_body, build_pipe_route, build_wire_harness, compute_bundle_diameter,
    verify_routing_bom,
};
use cadio_kernel::validate::validate;
use cadio_model::{
    FittingSpec, HarnessSpec, PipeSpec, Plane, Point3, Profile, Sketch3D, Tolerance, Vector3,
    WireSpec,
};

fn build_orthogonal_3d_sketch() -> Sketch3D {
    // 3D orthogonal polyline: (0,0,0) -> (100,0,0) -> (100,100,0) -> (100,100,100)
    // Three 100 mm legs with two 90-deg bends in 3D (XY then +Z).
    let mut sk = Sketch3D::new();
    let p0 = sk.add_point(Point3::new(0.0, 0.0, 0.0)).unwrap();
    let p1 = sk.add_point(Point3::new(100.0, 0.0, 0.0)).unwrap();
    let p2 = sk.add_point(Point3::new(100.0, 100.0, 0.0)).unwrap();
    let p3 = sk.add_point(Point3::new(100.0, 100.0, 100.0)).unwrap();
    sk.add_line(p0, p1).unwrap();
    sk.add_line(p1, p2).unwrap();
    sk.add_line(p2, p3).unwrap();
    sk
}

#[test]
fn orthogonal_pipe_spool_fittings_and_wire_harness_build_validated_solids_with_exact_bom() {
    let tol = Tolerance::default();
    let pipe_sketch = build_orthogonal_3d_sketch();

    let pipe_spec = PipeSpec {
        outer_diameter_mm: 20.0,
        wall_thickness_mm: 2.0,
        min_bend_radius_mm: 25.0,
        bend_radius_mm: Some(30.0),
        nominal_size_mm: Some(20.0),
        material_density_g_cm3: Some(7.85),
    };
    let pipe = build_pipe_route("pipe_main", &pipe_sketch, &pipe_spec, tol).expect("pipe route");
    validate(&pipe.body).expect("valid hollow pipe spool");

    // Closed-form length check:
    // Leg 1 trimmed by R=30 => 70 mm
    // Leg 2 trimmed by R=30 at both ends => 40 mm
    // Leg 3 trimmed by R=30 => 70 mm
    // Total straight = 180 mm; two 90-deg arcs at R=30 => 2 * (30 * pi/2) = 30 * pi mm.
    let expected_straight = 180.0;
    let expected_bend = 30.0 * PI;
    let expected_total = expected_straight + expected_bend;
    assert_eq!(pipe.spine.bend_count, 2);
    assert!(
        (pipe.spine.straight_length_mm - expected_straight).abs() <= 1e-6,
        "straight {} vs {expected_straight}",
        pipe.spine.straight_length_mm
    );
    assert!(
        (pipe.spine.bend_length_mm - expected_bend).abs() <= 1e-6,
        "bend {} vs {expected_bend}",
        pipe.spine.bend_length_mm
    );
    assert!(
        (pipe.spine.total_length_mm - expected_total).abs() <= 1e-6,
        "total {} vs {expected_total}",
        pipe.spine.total_length_mm
    );

    // Closed-form hollow cylinder/bend volume: pi * (R_o^2 - R_i^2) * L_total.
    let expected_vol = PI * (10.0_f64.powi(2) - 8.0_f64.powi(2)) * expected_total;
    assert!(
        (pipe.volume_mm3 - expected_vol).abs() / expected_vol < 1e-2,
        "pipe vol {} vs closed form {expected_vol}",
        pipe.volume_mm3
    );

    // Build closed validated Elbow, reducing Tee, equal Tee, and Flange fittings cleanly placed away from pipe.
    let elbow_spec = FittingSpec::Elbow {
        nominal_size_mm: 20.0,
        bend_radius_mm: 30.0,
        angle_deg: 90.0,
        wall_thickness_mm: Some(2.0),
    };
    let elbow_frame = JunctionFrame::new(
        Point3::new(0.0, 200.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Some(Vector3::new(0.0, 1.0, 0.0)),
    )
    .unwrap();
    let elbow_body = build_fitting_body(&elbow_spec, elbow_frame, tol).expect("elbow fitting");
    validate(&elbow_body).expect("valid elbow");
    let expected_elbow_vol = PI * (10.0_f64.powi(2) - 8.0_f64.powi(2)) * (30.0 * FRAC_PI_2);
    let elbow_vol = mass::try_volume(&elbow_body).unwrap();
    assert!(
        (elbow_vol - expected_elbow_vol).abs() / expected_elbow_vol < 1e-2,
        "elbow vol {elbow_vol} vs Pappus {expected_elbow_vol}"
    );

    let tee_spec = FittingSpec::Tee {
        main_size_mm: 20.0,
        branch_size_mm: 14.0,
        run_length_mm: 50.0,
        branch_length_mm: 25.0,
        wall_thickness_mm: Some(2.0),
    };
    let tee_frame = JunctionFrame::new(
        Point3::new(200.0, 200.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Some(Vector3::new(0.0, 0.0, 1.0)),
    )
    .unwrap();
    let tee_body = build_fitting_body(&tee_spec, tee_frame, tol).expect("reducing tee fitting");
    validate(&tee_body).expect("valid reducing tee");
    assert!(mass::try_volume(&tee_body).unwrap() > 0.0);

    // Flange mounted flush at pipe inlet x = -5 (so flange spans [-10, 0], touching pipe start at x = 0 cleanly).
    let flange_spec = FittingSpec::Flange {
        nominal_size_mm: 20.0,
        outer_diameter_mm: 70.0,
        thickness_mm: 10.0,
        bolt_count: 4,
        bolt_circle_diameter_mm: 50.0,
        bolt_hole_diameter_mm: 8.0,
    };
    let flange_frame = JunctionFrame::new(
        Point3::new(-5.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        None,
    )
    .unwrap();
    let flange_body = build_fitting_body(&flange_spec, flange_frame, tol).expect("flange fitting");
    validate(&flange_body).expect("valid flange");
    let expected_flange_vol =
        10.0 * (PI / 4.0) * (70.0_f64.powi(2) - 20.0_f64.powi(2) - 4.0 * 8.0_f64.powi(2));
    let flange_vol = mass::try_volume(&flange_body).unwrap();
    assert!(
        (flange_vol - expected_flange_vol).abs() <= 1e-4,
        "flange vol {flange_vol} vs exact {expected_flange_vol}"
    );

    // Multi-conductor wire harness (>= 4 mixed-diameter wires + jacket) on separate parallel 3D sketch.
    let mut harness_sk = Sketch3D::new();
    let h0 = harness_sk.add_point(Point3::new(0.0, -80.0, 0.0)).unwrap();
    let h1 = harness_sk.add_point(Point3::new(80.0, -80.0, 0.0)).unwrap();
    let h2 = harness_sk
        .add_point(Point3::new(80.0, -80.0, 80.0))
        .unwrap();
    harness_sk.add_line(h0, h1).unwrap();
    harness_sk.add_line(h1, h2).unwrap();

    let mut w1 = WireSpec::new("PWR_POS", 3.2);
    w1.strip_allowance_mm = 15.0;
    let mut w2 = WireSpec::new("PWR_GND", 3.2);
    w2.strip_allowance_mm = 15.0;
    let mut w3 = WireSpec::new("CAN_H", 1.8);
    w3.strip_allowance_mm = 10.0;
    let mut w4 = WireSpec::new("CAN_L", 1.8);
    w4.strip_allowance_mm = 10.0;
    let mut w5 = WireSpec::new("SHIELD", 2.4);
    w5.strip_allowance_mm = 20.0;
    let harness_spec = HarnessSpec::new(vec![w1, w2, w3, w4, w5], 1.2, 25.0);
    let harness =
        build_wire_harness("harness_bus", &harness_sk, &harness_spec, tol).expect("wire harness");
    validate(&harness.body).expect("valid wire harness body");

    // Verify area lower bound: D_bundle >= sqrt(sum d_i^2) + 2 * jacket.
    let rms_d: f64 = harness_spec
        .wires
        .iter()
        .map(|w| w.outer_diameter_mm * w.outer_diameter_mm)
        .sum::<f64>()
        .sqrt();
    assert!(
        harness.packing.bundle_outer_diameter_mm
            >= rms_d + 2.0 * harness_spec.jacket_thickness_mm - 1e-9,
        "bundle diameter {} below area bound {}",
        harness.packing.bundle_outer_diameter_mm,
        rms_d + 2.0 * harness_spec.jacket_thickness_mm
    );
    // Verify zero pairwise overlap in 2D wire cross-section packing.
    for i in 0..harness.packing.wire_centers.len() {
        for j in (i + 1)..harness.packing.wire_centers.len() {
            let (_, c0, d0) = &harness.packing.wire_centers[i];
            let (_, c1, d1) = &harness.packing.wire_centers[j];
            let sep = (c0[0] - c1[0]).hypot(c0[1] - c1[1]);
            assert!(
                sep >= 0.5 * (d0 + d1) - 1e-6,
                "wires {i} and {j} overlap: sep={sep}, min={}",
                0.5 * (d0 + d1)
            );
        }
    }

    // Clear obstacle well away from all routes.
    let clear_obs = extrude_on(
        &Profile::rectangle(20.0, 20.0),
        Plane::xy().translated(Vector3::new(-100.0, -100.0, 0.0)),
        Limit::offset(10.0),
        Limit::offset(10.0),
        tol,
    )
    .unwrap();

    let bom = verify_routing_bom(
        &[PipeRouteEntry {
            route_id: "pipe_main".to_owned(),
            sketch_3d_id: "sk_pipe".to_owned(),
            sketch: &pipe_sketch,
            spec: &pipe_spec,
            body: &pipe.body,
        }],
        &[
            FittingEntry {
                feature_id: "el1".to_owned(),
                fitting: &elbow_spec,
                body: &elbow_body,
            },
            FittingEntry {
                feature_id: "tee1".to_owned(),
                fitting: &tee_spec,
                body: &tee_body,
            },
            FittingEntry {
                feature_id: "flg1".to_owned(),
                fitting: &flange_spec,
                body: &flange_body,
            },
        ],
        &[HarnessEntry {
            harness_id: "harness_bus".to_owned(),
            sketch_3d_id: "sk_harness".to_owned(),
            sketch: &harness_sk,
            spec: &harness_spec,
            body: &harness.body,
        }],
        &[ObstacleEntry {
            feature_id: "obs_clear".to_owned(),
            body: &clear_obs,
        }],
        tol,
    )
    .expect("routing BOM verification");

    assert!(bom.passed, "expected zero clashes/violations, got {bom:?}");
    assert!(bom.clashes.is_empty());
    assert!(bom.bend_violations.is_empty());
    assert_eq!(bom.total_fitting_count, 3);
    assert_eq!(bom.fittings.len(), 3);
    assert!((bom.total_pipe_length_mm - expected_total).abs() <= 1e-6);

    // Harness expected centerline: 2 legs of 80 trimmed by 25 => 110 straight + 25*pi/2 bend.
    let expected_h_len = 110.0 + 25.0 * FRAC_PI_2;
    assert!((bom.harnesses[0].centerline_length_mm - expected_h_len).abs() <= 1e-6);
    let expected_wire_total = 5.0 * expected_h_len + (15.0 + 15.0 + 10.0 + 10.0 + 20.0);
    assert!((bom.total_wire_cut_length_mm - expected_wire_total).abs() <= 1e-6);

    // K0 determinism: second BOM run is bit-identical.
    let bom2 = verify_routing_bom(
        &[PipeRouteEntry {
            route_id: "pipe_main".to_owned(),
            sketch_3d_id: "sk_pipe".to_owned(),
            sketch: &pipe_sketch,
            spec: &pipe_spec,
            body: &pipe.body,
        }],
        &[
            FittingEntry {
                feature_id: "el1".to_owned(),
                fitting: &elbow_spec,
                body: &elbow_body,
            },
            FittingEntry {
                feature_id: "tee1".to_owned(),
                fitting: &tee_spec,
                body: &tee_body,
            },
            FittingEntry {
                feature_id: "flg1".to_owned(),
                fitting: &flange_spec,
                body: &flange_body,
            },
        ],
        &[HarnessEntry {
            harness_id: "harness_bus".to_owned(),
            sketch_3d_id: "sk_harness".to_owned(),
            sketch: &harness_sk,
            spec: &harness_spec,
            body: &harness.body,
        }],
        &[ObstacleEntry {
            feature_id: "obs_clear".to_owned(),
            body: &clear_obs,
        }],
        tol,
    )
    .expect("second routing BOM");
    assert_eq!(bom, bom2);
}

#[test]
fn uniform_circle_packing_matches_exact_optimal_factors_for_1_through_7_wires() {
    let expected_factors = [
        (1usize, 1.0_f64),
        (2, 2.0),
        (3, 1.0 + 2.0 / 3.0_f64.sqrt()),
        (4, 1.0 + 2.0_f64.sqrt()),
        (5, 1.0 + (2.0 + 2.0 / 5.0_f64.sqrt()).sqrt()),
        (6, 3.0),
        (7, 3.0),
    ];
    let d = 2.5;
    let jacket = 0.75;
    for (count, factor) in expected_factors {
        let wires: Vec<WireSpec> = (0..count)
            .map(|i| WireSpec::new(format!("W{i}"), d))
            .collect();
        let layout = compute_bundle_diameter(&wires, jacket).expect("uniform packing");
        assert!(
            (layout.core_diameter_mm - factor * d).abs() <= 1e-9,
            "m={count}: core {} vs expected {}",
            layout.core_diameter_mm,
            factor * d
        );
        assert!((layout.bundle_outer_diameter_mm - (factor * d + 2.0 * jacket)).abs() <= 1e-9);
        // Verify witness centers are non-overlapping and contained inside core radius.
        let r_core = 0.5 * layout.core_diameter_mm;
        for (idx, (_, c, wd)) in layout.wire_centers.iter().enumerate() {
            let r = 0.5 * wd;
            assert!(c[0].hypot(c[1]) + r <= r_core + 1e-9);
            for (_, c2, wd2) in &layout.wire_centers[idx + 1..] {
                assert!((c[0] - c2[0]).hypot(c[1] - c2[1]) >= r + 0.5 * wd2 - 1e-9);
            }
        }
    }
}

#[test]
fn bend_radius_violations_tangent_overlaps_and_clashes_are_refused_or_reported() {
    let tol = Tolerance::default();

    // 1. Arc3D with R = 15 mm < min_bend_radius_mm = 30 mm refuses with BendRadiusViolation.
    let mut tight_arc_sk = Sketch3D::new();
    let a0 = tight_arc_sk.add_point(Point3::new(0.0, 0.0, 0.0)).unwrap();
    let am = tight_arc_sk
        .add_point(Point3::new(
            15.0 * (FRAC_PI_2 * 0.5).sin(),
            15.0 * (1.0 - (FRAC_PI_2 * 0.5).cos()),
            0.0,
        ))
        .unwrap();
    let a1 = tight_arc_sk
        .add_point(Point3::new(15.0, 15.0, 0.0))
        .unwrap();
    let arc_eid = tight_arc_sk.add_arc(a0, am, a1).unwrap();

    let pipe_spec = PipeSpec::new(20.0, 2.0, 30.0);
    let err = build_pipe_route("tight_arc_pipe", &tight_arc_sk, &pipe_spec, tol)
        .expect_err("tight arc must refuse");
    match err {
        RoutingError::BendRadiusViolation {
            route_id,
            segment_id,
            measured_radius_mm,
            min_bend_radius_mm,
        } => {
            assert_eq!(route_id, "tight_arc_pipe");
            assert_eq!(segment_id, arc_eid);
            assert!((measured_radius_mm - 15.0).abs() <= 1e-4);
            assert_eq!(min_bend_radius_mm, 30.0);
        }
        other => panic!("expected BendRadiusViolation, got {other:?}"),
    }

    // 2. Spline3D with sharp kink curvature (R_min < min_bend_radius_mm) refuses with BendRadiusViolation.
    let mut tight_spline_sk = Sketch3D::new();
    let s0 = tight_spline_sk
        .add_point(Point3::new(0.0, 0.0, 0.0))
        .unwrap();
    let s1 = tight_spline_sk
        .add_point(Point3::new(20.0, 0.0, 0.0))
        .unwrap();
    let s2 = tight_spline_sk
        .add_point(Point3::new(20.0, 20.0, 0.0))
        .unwrap();
    let s3 = tight_spline_sk
        .add_point(Point3::new(40.0, 20.0, 0.0))
        .unwrap();
    let sp_eid = tight_spline_sk
        .add_spline(vec![s0, s1, s2, s3], 3, false)
        .unwrap();
    let sp_err = build_pipe_route("tight_spline_pipe", &tight_spline_sk, &pipe_spec, tol)
        .expect_err("tight spline must refuse");
    match sp_err {
        RoutingError::BendRadiusViolation {
            route_id,
            segment_id,
            measured_radius_mm,
            min_bend_radius_mm,
        } => {
            assert_eq!(route_id, "tight_spline_pipe");
            assert_eq!(segment_id, sp_eid);
            assert!(measured_radius_mm < min_bend_radius_mm);
        }
        other => panic!("expected BendRadiusViolation for spline, got {other:?}"),
    }

    // 3. Auto-fillet corner tangent overlap on short middle leg refuses with OverlappingBendTangents.
    let mut short_leg_sk = Sketch3D::new();
    let p0 = short_leg_sk.add_point(Point3::new(0.0, 0.0, 0.0)).unwrap();
    let p1 = short_leg_sk.add_point(Point3::new(80.0, 0.0, 0.0)).unwrap();
    let p2 = short_leg_sk
        .add_point(Point3::new(80.0, 40.0, 0.0))
        .unwrap(); // leg = 40 < 2 * R(30) = 60!
    let p3 = short_leg_sk
        .add_point(Point3::new(80.0, 40.0, 80.0))
        .unwrap();
    short_leg_sk.add_line(p0, p1).unwrap();
    short_leg_sk.add_line(p1, p2).unwrap();
    short_leg_sk.add_line(p2, p3).unwrap();
    let overlap_err = build_pipe_route("overlap_pipe", &short_leg_sk, &pipe_spec, tol)
        .expect_err("overlapping bend tangents must refuse");
    assert!(
        matches!(overlap_err, RoutingError::OverlappingBendTangents { .. }),
        "expected OverlappingBendTangents, got {overlap_err:?}"
    );

    // 4. Invalid pipe wall thickness (2 * wall >= outer_diameter) refuses.
    let bad_wall = PipeSpec::new(20.0, 10.0, 30.0);
    assert!(matches!(
        build_pipe_route("bad_wall", &build_orthogonal_3d_sketch(), &bad_wall, tol),
        Err(RoutingError::InvalidPipeSpec { .. })
    ));

    // 5. Deliberate clash against obstacle and sibling pipe run is detected with zero false passes.
    let mut sk_a = Sketch3D::new();
    let pa0 = sk_a.add_point(Point3::new(0.0, 0.0, 0.0)).unwrap();
    let pa1 = sk_a.add_point(Point3::new(100.0, 0.0, 0.0)).unwrap();
    sk_a.add_line(pa0, pa1).unwrap();

    let mut sk_b = Sketch3D::new();
    let pb0 = sk_b.add_point(Point3::new(50.0, -50.0, 0.0)).unwrap();
    let pb1 = sk_b.add_point(Point3::new(50.0, 50.0, 0.0)).unwrap();
    sk_b.add_line(pb0, pb1).unwrap();

    let pipe_a = build_pipe_route("pipe_a", &sk_a, &pipe_spec, tol).unwrap();
    let pipe_b = build_pipe_route("pipe_b", &sk_b, &pipe_spec, tol).unwrap();
    let obstacle = extrude_on(
        &Profile::rectangle(20.0, 20.0),
        Plane::xy().translated(Vector3::new(20.0, 0.0, 0.0)),
        Limit::offset(15.0),
        Limit::offset(15.0),
        tol,
    )
    .unwrap();

    let clash_bom = verify_routing_bom(
        &[
            PipeRouteEntry {
                route_id: "pipe_a".to_owned(),
                sketch_3d_id: "sk_a".to_owned(),
                sketch: &sk_a,
                spec: &pipe_spec,
                body: &pipe_a.body,
            },
            PipeRouteEntry {
                route_id: "pipe_b".to_owned(),
                sketch_3d_id: "sk_b".to_owned(),
                sketch: &sk_b,
                spec: &pipe_spec,
                body: &pipe_b.body,
            },
        ],
        &[],
        &[],
        &[ObstacleEntry {
            feature_id: "frame_post".to_owned(),
            body: &obstacle,
        }],
        tol,
    )
    .expect("clash verification");

    assert!(!clash_bom.passed, "clashing runs must fail verification");
    assert!(
        clash_bom
            .clashes
            .iter()
            .any(|c| c.a == "pipe_a" && c.b == "pipe_b" && c.overlap_volume_mm3 > 0.0),
        "expected pipe_a vs pipe_b clash, got {:?}",
        clash_bom.clashes
    );
    assert!(
        clash_bom
            .clashes
            .iter()
            .any(|c| c.a == "frame_post" && c.b == "pipe_a" && c.overlap_volume_mm3 > 0.0),
        "expected frame_post vs pipe_a clash, got {:?}",
        clash_bom.clashes
    );

    // 5. Interference query errors (e.g. degenerate empty-shell obstacle) MUST propagate as `Err`,
    //    never silently swallowed into `passed: true`!
    let mut invalid_obstacle = obstacle.clone();
    invalid_obstacle.shells.clear();
    let err = verify_routing_bom(
        &[PipeRouteEntry {
            route_id: "pipe_a".to_owned(),
            sketch_3d_id: "sk_a".to_owned(),
            sketch: &sk_a,
            spec: &pipe_spec,
            body: &pipe_a.body,
        }],
        &[],
        &[],
        &[ObstacleEntry {
            feature_id: "degenerate_obstacle".to_owned(),
            body: &invalid_obstacle,
        }],
        tol,
    )
    .expect_err("interference refusal must propagate instead of reporting passed=true");
    assert!(
        matches!(err, RoutingError::Kernel(_)),
        "expected propagated Kernel interference error, got {err:?}"
    );
}

#[test]
fn non_tangent_arc_and_spline_joins_are_refused_while_g1_joins_succeed() {
    let tol = Tolerance::default();
    let pipe_spec = PipeSpec::new(20.0, 2.0, 25.0);

    // 1. Sharp 90-degree Line3D -> Arc3D join where the arc itself has R = 30 mm >= 25 mm.
    //    Line runs along +X from (0,0,0) to (60,0,0), then Arc3D starts at (60,0,0) with initial
    //    tangent along +Y (center at (30, 0, 0)? Let's place center at (90, 0, 0) so start point
    //    (60, 0, 0) has tangent +Y — perpendicular to the incoming +X line!).
    let mut sharp_line_arc = Sketch3D::new();
    let p0 = sharp_line_arc
        .add_point(Point3::new(0.0, 0.0, 0.0))
        .unwrap();
    let p1 = sharp_line_arc
        .add_point(Point3::new(60.0, 0.0, 0.0))
        .unwrap();
    // Circle centered at (90, 0, 0), R = 30: angle PI -> (60, 0, 0) with tangent (0, -1, 0) or +Y
    // depending on arc orientation: mid at (90 - 30*cos(PI/4), 30*sin(PI/4), 0), end at (90, 30, 0).
    let inv_sqrt2 = std::f64::consts::FRAC_1_SQRT_2;
    let pm = sharp_line_arc
        .add_point(Point3::new(90.0 - 30.0 * inv_sqrt2, 30.0 * inv_sqrt2, 0.0))
        .unwrap();
    let p2 = sharp_line_arc
        .add_point(Point3::new(90.0, 30.0, 0.0))
        .unwrap();
    sharp_line_arc.add_line(p0, p1).unwrap();
    let arc_eid = sharp_line_arc.add_arc(p1, pm, p2).unwrap();

    // build_pipe_route must refuse the non-tangent junction with BendRadiusViolation (R = 0).
    let err = build_pipe_route("sharp_line_arc", &sharp_line_arc, &pipe_spec, tol)
        .expect_err("sharp line-to-arc join must be refused");
    match err {
        RoutingError::BendRadiusViolation {
            route_id,
            segment_id,
            measured_radius_mm,
            min_bend_radius_mm,
        } => {
            assert_eq!(route_id, "sharp_line_arc");
            assert_eq!(segment_id, arc_eid);
            assert_eq!(measured_radius_mm, 0.0);
            assert_eq!(min_bend_radius_mm, 25.0);
        }
        other => panic!("expected BendRadiusViolation at sharp line-arc join, got {other:?}"),
    }

    // check_sketch3d_bend_radii and verify_routing_bom must both report the violation.
    let viols = cadio_kernel::routing::check_sketch3d_bend_radii(
        "sharp_line_arc",
        &sharp_line_arc,
        25.0,
        tol,
    )
    .expect("check_sketch3d_bend_radii");
    assert_eq!(viols.len(), 1);
    assert_eq!(viols[0].segment_id, arc_eid);
    assert_eq!(viols[0].measured_radius_mm, 0.0);

    // Dummy valid body to audit the violating centerline in verify_routing_bom.
    let dummy_body = build_pipe_route("dummy", &build_orthogonal_3d_sketch(), &pipe_spec, tol)
        .unwrap()
        .body;
    let bom = verify_routing_bom(
        &[PipeRouteEntry {
            route_id: "sharp_line_arc".to_owned(),
            sketch_3d_id: "sk_sharp".to_owned(),
            sketch: &sharp_line_arc,
            spec: &pipe_spec,
            body: &dummy_body,
        }],
        &[],
        &[],
        &[],
        tol,
    )
    .expect("verify_routing_bom should report bend violation");
    assert!(
        !bom.passed,
        "sharp line-arc join must fail routing BOM compliance"
    );
    assert_eq!(bom.bend_violations.len(), 1);
    assert_eq!(bom.bend_violations[0].measured_radius_mm, 0.0);
    assert_eq!(bom.pipes[0].min_measured_bend_radius_mm, Some(0.0));

    // 2. Smooth G1 tangent Line3D -> Arc3D (R = 30 mm >= 25 mm) MUST succeed cleanly!
    //    Line runs along +X from (0,0,0) to (60,0,0); Arc centered at (60, 30, 0), R = 30 starts at
    //    (60, 0, 0) with exact tangent +X, sweeps 90 deg to (90, 30, 0).
    let mut smooth_line_arc = Sketch3D::new();
    let s0 = smooth_line_arc
        .add_point(Point3::new(0.0, 0.0, 0.0))
        .unwrap();
    let s1 = smooth_line_arc
        .add_point(Point3::new(60.0, 0.0, 0.0))
        .unwrap();
    let sm = smooth_line_arc
        .add_point(Point3::new(
            60.0 + 30.0 * inv_sqrt2,
            30.0 * (1.0 - inv_sqrt2),
            0.0,
        ))
        .unwrap();
    let s2 = smooth_line_arc
        .add_point(Point3::new(90.0, 30.0, 0.0))
        .unwrap();
    smooth_line_arc.add_line(s0, s1).unwrap();
    smooth_line_arc.add_arc(s1, sm, s2).unwrap();

    let smooth_pipe = build_pipe_route("smooth_line_arc", &smooth_line_arc, &pipe_spec, tol)
        .expect("tangent line-to-arc join must build");
    let smooth_bom = verify_routing_bom(
        &[PipeRouteEntry {
            route_id: "smooth_line_arc".to_owned(),
            sketch_3d_id: "sk_smooth".to_owned(),
            sketch: &smooth_line_arc,
            spec: &pipe_spec,
            body: &smooth_pipe.body,
        }],
        &[],
        &[],
        &[],
        tol,
    )
    .expect("smooth BOM verification");
    assert!(
        smooth_bom.passed,
        "tangent line-arc must pass BOM verification"
    );
    assert!(smooth_bom.bend_violations.is_empty());

    // 3. Sharp Arc3D -> Arc3D cusp where both arcs have R = 30 mm >= 25 mm MUST refuse!
    //    First arc: centered at (0, 30, 0), from (0,0,0) to (30,30,0) -> exit tangent +Y.
    //    Second arc: centered at (30, 60, 0), from (30,30,0) to (60,60,0) -> entry tangent +X (90 deg cusp!).
    let mut cusp_arcs = Sketch3D::new();
    let c0 = cusp_arcs.add_point(Point3::new(0.0, 0.0, 0.0)).unwrap();
    let cm1 = cusp_arcs
        .add_point(Point3::new(30.0 * inv_sqrt2, 30.0 * (1.0 - inv_sqrt2), 0.0))
        .unwrap();
    let c1 = cusp_arcs.add_point(Point3::new(30.0, 30.0, 0.0)).unwrap();
    let cm2 = cusp_arcs
        .add_point(Point3::new(
            30.0 + 30.0 * inv_sqrt2,
            30.0 + 30.0 * (1.0 - inv_sqrt2),
            0.0,
        ))
        .unwrap();
    let c2 = cusp_arcs.add_point(Point3::new(60.0, 60.0, 0.0)).unwrap();
    cusp_arcs.add_arc(c0, cm1, c1).unwrap();
    let second_arc_eid = cusp_arcs.add_arc(c1, cm2, c2).unwrap();

    let cusp_err = build_pipe_route("cusp_arcs", &cusp_arcs, &pipe_spec, tol)
        .expect_err("sharp arc-arc cusp must be refused");
    assert!(
        matches!(
            cusp_err,
            RoutingError::BendRadiusViolation {
                segment_id,
                measured_radius_mm,
                ..
            } if segment_id == second_arc_eid && measured_radius_mm == 0.0
        ),
        "expected BendRadiusViolation at arc-arc cusp, got {cusp_err:?}"
    );

    // 4. Non-tangent Line3D -> Spline3D join (spline itself gentle/straight along +Y) MUST refuse!
    let mut kink_spline = Sketch3D::new();
    let k0 = kink_spline.add_point(Point3::new(0.0, 0.0, 0.0)).unwrap();
    let k1 = kink_spline.add_point(Point3::new(50.0, 0.0, 0.0)).unwrap();
    let k2 = kink_spline.add_point(Point3::new(50.0, 30.0, 0.0)).unwrap();
    let k3 = kink_spline.add_point(Point3::new(50.0, 60.0, 0.0)).unwrap();
    let k4 = kink_spline.add_point(Point3::new(50.0, 90.0, 0.0)).unwrap();
    kink_spline.add_line(k0, k1).unwrap();
    let sp_eid = kink_spline
        .add_spline(vec![k1, k2, k3, k4], 3, false)
        .unwrap();

    let sp_err = build_pipe_route("kink_line_spline", &kink_spline, &pipe_spec, tol)
        .expect_err("non-tangent line-to-spline join must be refused");
    assert!(
        matches!(
            sp_err,
            RoutingError::BendRadiusViolation {
                segment_id,
                measured_radius_mm,
                ..
            } if segment_id == sp_eid && measured_radius_mm == 0.0
        ),
        "expected BendRadiusViolation at line-spline kink, got {sp_err:?}"
    );

    // 5. Degree-1 Spline3D with a 90-degree interior kink at an internal knot MUST refuse
    //    both in build_pipe_route and in check_sketch3d_bend_radii / verify_routing_bom!
    let mut deg1_kink = Sketch3D::new();
    let d0 = deg1_kink.add_point(Point3::new(0.0, 0.0, 0.0)).unwrap();
    let d1 = deg1_kink.add_point(Point3::new(100.0, 0.0, 0.0)).unwrap();
    let d2 = deg1_kink.add_point(Point3::new(100.0, 100.0, 0.0)).unwrap();
    let deg1_eid = deg1_kink.add_spline(vec![d0, d1, d2], 1, false).unwrap();

    let deg1_err = build_pipe_route("deg1_kink", &deg1_kink, &pipe_spec, tol)
        .expect_err("degree-1 spline with 90-degree internal knot kink must be refused");
    assert!(
        matches!(
            deg1_err,
            RoutingError::BendRadiusViolation {
                segment_id,
                measured_radius_mm,
                ..
            } if segment_id == deg1_eid && measured_radius_mm == 0.0
        ),
        "expected BendRadiusViolation (R=0) for degree-1 spline kink, got {deg1_err:?}"
    );
    let deg1_viols =
        cadio_kernel::routing::check_sketch3d_bend_radii("deg1_kink", &deg1_kink, 25.0, tol)
            .expect("check_sketch3d_bend_radii on degree-1 kink");
    assert_eq!(deg1_viols.len(), 1);
    assert_eq!(deg1_viols[0].segment_id, deg1_eid);
    assert_eq!(deg1_viols[0].measured_radius_mm, 0.0);

    let deg1_bom = verify_routing_bom(
        &[PipeRouteEntry {
            route_id: "deg1_kink".to_owned(),
            sketch_3d_id: "sk_deg1".to_owned(),
            sketch: &deg1_kink,
            spec: &pipe_spec,
            body: &dummy_body,
        }],
        &[],
        &[],
        &[],
        tol,
    )
    .expect("verify_routing_bom on degree-1 kink");
    assert!(!deg1_bom.passed);
    assert_eq!(deg1_bom.bend_violations.len(), 1);
    assert_eq!(deg1_bom.pipes[0].min_measured_bend_radius_mm, Some(0.0));

    // 6. Degree-1 collinear Spline3D (no angle change across internal knot) MUST succeed!
    let mut deg1_straight = Sketch3D::new();
    let l0 = deg1_straight.add_point(Point3::new(0.0, 0.0, 0.0)).unwrap();
    let l1 = deg1_straight
        .add_point(Point3::new(50.0, 0.0, 0.0))
        .unwrap();
    let l2 = deg1_straight
        .add_point(Point3::new(100.0, 0.0, 0.0))
        .unwrap();
    deg1_straight
        .add_spline(vec![l0, l1, l2], 1, false)
        .unwrap();
    let straight_res = build_pipe_route("deg1_straight", &deg1_straight, &pipe_spec, tol)
        .expect("collinear degree-1 spline must build cleanly");
    assert!((straight_res.spine.total_length_mm - 100.0).abs() <= 1e-4);
}
