//! Wave 3C kernel verification for constrained 3D Sketch (`SketchSystem3`) and
//! deterministic wire lowering (`sketch3d_wire`) into sweeps, hollow tubes, and spatial weldments.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::f64::consts::PI;

use cadio_kernel::constraint::{ConstraintStatus, SketchSystem3, SolveOptions};
use cadio_kernel::error::KernelError;
use cadio_kernel::loft::{SweepOptions, sweep_along_curve, sweep_hollow_tube};
use cadio_kernel::sketch3d_wire::{
    lower_sketch3d_spine, lower_sketch3d_weldment_segments, sweep_along_sketch3d,
    sweep_hollow_tube_along_sketch3d,
};
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_kernel::validate::validate;
use cadio_kernel::weldment::{
    build_weld_member_body, measure_cut_member, required_miter_stock_extensions,
    trim_miter_pair_from_members,
};
use cadio_model::commands::WeldMemberParams;
use cadio_model::{
    Axis3D, Plane, Point3, Profile, Sketch3D, Sketch3DConstraint, Tolerance, Vector3,
    compute_arc3d_geometry,
};

fn build_3d_rectangular_frame() -> SketchSystem3 {
    // 4 corners in the tilted/elevated Z=20 plane, solved from perturbed initial guesses
    // using Fixed, AlongAxis, Parallel, Perpendicular, Distance, EqualLength, OnPlane.
    // Total variables: 4 points * 3 = 12 DOF.
    // Equations:
    //   p0 Fixed (3)
    //   l0 (p0->p1) AlongAxis X (2), Distance(p0, p1, 80) (1)  => fixes p1 (3)
    //   l1 (p1->p2) Perpendicular(l0, l1) (1), OnPlane(p2, Z=20) (1), Distance(p1, p2, 50) (1) => fixes p2 (3)
    //   l2 (p2->p3) Parallel(l0, l2) (2), EqualLength(l0, l2) (1) => fixes p3 (3)
    // Total = 12 independent rows => exact rank 12, DOF 0, WellConstrained (zero false over-constraint!).
    let mut sys = SketchSystem3::new();
    let p0 = sys.add_point(1.0, -2.0, 18.0).unwrap();
    let p1 = sys.add_point(75.0, 4.0, 23.0).unwrap();
    let p2 = sys.add_point(82.0, 46.0, 17.0).unwrap();
    let p3 = sys.add_point(3.0, 52.0, 24.0).unwrap();

    let l0 = sys.add_line(p0, p1).unwrap();
    let l1 = sys.add_line(p1, p2).unwrap();
    let l2 = sys.add_line(p2, p3).unwrap();
    let _l3 = sys.add_line(p3, p0).unwrap();

    sys.fix_point(p0, Point3::new(0.0, 0.0, 20.0)).unwrap();
    sys.along_axis(l0, Axis3D::X).unwrap();
    sys.distance(p0, p1, 80.0).unwrap();

    let z20_plane = Plane::new(
        Point3::new(0.0, 0.0, 20.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    sys.perpendicular(l0, l1).unwrap();
    sys.on_plane(p2, z20_plane).unwrap();
    sys.distance(p1, p2, 50.0).unwrap();

    sys.parallel(l0, l2).unwrap();
    sys.equal_length(l0, l2).unwrap();
    sys
}

#[test]
fn rectangular_3d_frame_solves_well_constrained_with_exact_2row_collinearity_and_k0_determinism() {
    let mut sys_a = build_3d_rectangular_frame();
    assert_eq!(
        sys_a.row_count(),
        12,
        "AlongAxis (2) and Parallel (2) must emit strictly 2 rows each (total 12 rows for 12 vars)"
    );
    let report_a = sys_a.solve(&SolveOptions::default()).unwrap();
    assert!(
        report_a.residual <= 1e-9,
        "residual too large: {}",
        report_a.residual
    );
    assert_eq!(report_a.rank, 12);
    assert_eq!(report_a.dof, 0);
    assert_eq!(report_a.status, ConstraintStatus::WellConstrained);

    let p0 = sys_a.point(0).unwrap();
    let p1 = sys_a.point(1).unwrap();
    let p2 = sys_a.point(2).unwrap();
    let p3 = sys_a.point(3).unwrap();

    assert!(p0.distance(Point3::new(0.0, 0.0, 20.0)) < 1e-9);
    assert!(p1.distance(Point3::new(80.0, 0.0, 20.0)) < 1e-9);
    assert!(p2.distance(Point3::new(80.0, 50.0, 20.0)) < 1e-9);
    assert!(p3.distance(Point3::new(0.0, 50.0, 20.0)) < 1e-9);

    // K0 bit-identical determinism across consecutive solves.
    let mut sys_b = build_3d_rectangular_frame();
    let report_b = sys_b.solve(&SolveOptions::default()).unwrap();
    assert_eq!(report_a, report_b);
    for i in 0..4 {
        let a = sys_a.point(i).unwrap();
        let b = sys_b.point(i).unwrap();
        assert_eq!(a.x.to_bits(), b.x.to_bits());
        assert_eq!(a.y.to_bits(), b.y.to_bits());
        assert_eq!(a.z.to_bits(), b.z.to_bits());
    }
}

/// Build a spatial 3D coolant tube centerline combining:
/// - Three orthogonal `Line3D` runs (`AlongAxis` X, Y, Z; `Distance`; `EqualLength`; `Perpendicular`; `OnPlane`),
/// - Two connecting 90-degree `Arc3D` bends (`R = 20 mm`) constrained `Tangent` at `Coincident` join points,
/// - A `Spline3D` transition segment constrained `Tangent` to the third run and `Angle` (45 deg) to the X axis.
fn build_3d_tangent_bend_tube_sketch() -> Sketch3D {
    let mut sk = Sketch3D::new();
    let r = 20.0_f64;
    let s45 = std::f64::consts::FRAC_1_SQRT_2;

    // Run 1 along +X: (0,0,0) -> (60,0,0) (with slight perturbation on unconstrained coords)
    let p0 = sk.add_point(Point3::new(0.2, -0.1, 0.1)).unwrap();
    let p1 = sk.add_point(Point3::new(58.0, 1.5, -1.0)).unwrap();

    // Arc 1 (XY plane, centre (60, 20, 0), R=20, 90 deg from (60,0,0) to (80,20,0))
    // Separate start point p1b joined via Coincident(p1, p1b) to exercise Coincident + Tangent!
    let p1b = sk.add_point(Point3::new(60.5, -0.5, 0.4)).unwrap();
    let pm1 = sk
        .add_point(Point3::new(60.0 + r * s45 + 1.0, 20.0 - r * s45 - 0.8, 0.5))
        .unwrap();
    let p2 = sk.add_point(Point3::new(79.0, 21.0, -0.5)).unwrap();

    // Run 2 along +Y: (80,20,0) -> (80,80,0) (EqualLength to Run 1 = 60 mm)
    let p3 = sk.add_point(Point3::new(81.0, 77.0, 0.8)).unwrap();

    // Arc 2 (YZ plane at X=80, centre (80, 80, 20), R=20, 90 deg from (80,80,0) to (80,100,20))
    let pm2 = sk
        .add_point(Point3::new(
            80.5,
            80.0 + r * s45 - 0.7,
            20.0 - r * s45 + 0.9,
        ))
        .unwrap();
    let p4 = sk.add_point(Point3::new(79.5, 99.0, 21.0)).unwrap();

    // Run 3 along +Z: (80,100,20) -> (80,100,60) (length 40 mm)
    let p5 = sk.add_point(Point3::new(81.0, 101.0, 58.0)).unwrap();

    // Spline3D outlet transition from p5 (80,100,60) curving smoothly in the X-Z plane at Y=100
    // starting tangent to +Z (Run 3) and curving toward a 45-degree chord angle with Run 1 (+X).
    let ps1 = sk.add_point(Point3::new(81.5, 101.0, 75.0)).unwrap();
    let ps2 = sk.add_point(Point3::new(98.0, 99.2, 92.0)).unwrap();
    let ps3 = sk.add_point(Point3::new(118.0, 100.5, 102.0)).unwrap();

    let e_run1 = sk.add_line(p0, p1).unwrap();
    let e_arc1 = sk.add_arc(p1b, pm1, p2).unwrap();
    let e_run2 = sk.add_line(p2, p3).unwrap();
    let e_arc2 = sk.add_arc(p3, pm2, p4).unwrap();
    let e_run3 = sk.add_line(p4, p5).unwrap();
    let e_spline = sk.add_spline(vec![p5, ps1, ps2, ps3], 3, false).unwrap();

    let xy_plane = Plane::xy();
    let x80_plane = Plane::new(
        Point3::new(80.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
    );
    let y100_plane = Plane::new(
        Point3::new(0.0, 100.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );

    // Run 1: Fixed origin, AlongAxis X, length 60 mm.
    sk.add_constraint(Sketch3DConstraint::Fixed {
        point: p0,
        target: Point3::new(0.0, 0.0, 0.0),
    })
    .unwrap();
    sk.add_constraint(Sketch3DConstraint::AlongAxis {
        line: e_run1,
        axis: Axis3D::X,
    })
    .unwrap();
    sk.add_constraint(Sketch3DConstraint::Distance {
        a: p0,
        b: p1,
        value: 60.0,
    })
    .unwrap();

    // Join Run 1 -> Arc 1 via Coincident + Tangent, keep p2 in XY plane with exact 90-deg chord.
    // Note: Tangent(e_run1, e_arc1) already places pm1 in the plane of e_run1 & p2 (XY),
    // and Tangent(e_arc1, e_run2) + Perpendicular(e_run1, e_run2) uniquely fixes p2 = (80, 20, 0)
    // and Run 2 along +Y with zero redundant rows!
    sk.add_constraint(Sketch3DConstraint::Coincident { a: p1, b: p1b })
        .unwrap();
    sk.add_constraint(Sketch3DConstraint::Tangent {
        a: e_run1,
        b: e_arc1,
        at: p1,
    })
    .unwrap();
    sk.add_constraint(Sketch3DConstraint::OnPlane {
        point: p2,
        plane: xy_plane,
    })
    .unwrap();
    sk.add_constraint(Sketch3DConstraint::Distance {
        a: p1b,
        b: p2,
        value: r * 2.0_f64.sqrt(),
    })
    .unwrap();

    // Run 2: Tangent to Arc 1 at p2, Perpendicular to Run 1, EqualLength to Run 1 (60 mm).
    sk.add_constraint(Sketch3DConstraint::Tangent {
        a: e_arc1,
        b: e_run2,
        at: p2,
    })
    .unwrap();
    sk.add_constraint(Sketch3DConstraint::Perpendicular {
        a: e_run1,
        b: e_run2,
    })
    .unwrap();
    sk.add_constraint(Sketch3DConstraint::EqualLength {
        a: e_run1,
        b: e_run2,
    })
    .unwrap();

    // Arc 2: Tangent to Run 2 at p3, p4 in X=80 plane, Tangent to Run 3 at p4, Perpendicular to Run 2.
    sk.add_constraint(Sketch3DConstraint::Tangent {
        a: e_run2,
        b: e_arc2,
        at: p3,
    })
    .unwrap();
    sk.add_constraint(Sketch3DConstraint::OnPlane {
        point: p4,
        plane: x80_plane,
    })
    .unwrap();
    sk.add_constraint(Sketch3DConstraint::Distance {
        a: p3,
        b: p4,
        value: r * 2.0_f64.sqrt(),
    })
    .unwrap();

    // Run 3: Tangent to Arc 2 at p4, Perpendicular to Run 2 (forces +Z in X=80 plane), length 40 mm.
    sk.add_constraint(Sketch3DConstraint::Tangent {
        a: e_arc2,
        b: e_run3,
        at: p4,
    })
    .unwrap();
    sk.add_constraint(Sketch3DConstraint::Perpendicular {
        a: e_run2,
        b: e_run3,
    })
    .unwrap();
    sk.add_constraint(Sketch3DConstraint::Distance {
        a: p4,
        b: p5,
        value: 40.0,
    })
    .unwrap();

    // Spline3D: Tangent to Run 3 at p5 (places ps1 along +Z at Y=100 automatically),
    // ps2 & ps3 on Y=100 plane, outlet chord at 45 deg to Run 1, distance 60 mm.
    sk.add_constraint(Sketch3DConstraint::Tangent {
        a: e_run3,
        b: e_spline,
        at: p5,
    })
    .unwrap();
    sk.add_constraint(Sketch3DConstraint::OnPlane {
        point: ps2,
        plane: y100_plane,
    })
    .unwrap();
    sk.add_constraint(Sketch3DConstraint::OnPlane {
        point: ps3,
        plane: y100_plane,
    })
    .unwrap();
    sk.add_constraint(Sketch3DConstraint::Angle {
        a: e_run1,
        b: e_spline,
        degrees: 45.0,
    })
    .unwrap();
    sk.add_constraint(Sketch3DConstraint::Distance {
        a: p5,
        b: ps3,
        value: 60.0,
    })
    .unwrap();

    sk
}

#[test]
fn tangent_bend_tube_centerline_solves_and_feeds_sweeps_and_hollow_tubes() {
    let mut sk = build_3d_tangent_bend_tube_sketch();
    let report = SketchSystem3::solve_sketch3d(&mut sk, &SolveOptions::default()).unwrap();
    assert!(
        report.residual <= 1e-9,
        "3D tube sketch failed to converge: {report:?}"
    );
    assert!(
        !matches!(
            report.status,
            ConstraintStatus::Inconsistent { .. } | ConstraintStatus::OverConstrained { .. }
        ),
        "expected no false over-constraint or conflict, got {report:?}"
    );

    // Check solved geometry invariants to <= 1e-6.
    let p0 = sk.point(0).unwrap();
    let p1 = sk.point(1).unwrap();
    let p1b = sk.point(2).unwrap();
    let pm1 = sk.point(3).unwrap();
    let p2 = sk.point(4).unwrap();
    let p3 = sk.point(5).unwrap();
    let pm2 = sk.point(6).unwrap();
    let p4 = sk.point(7).unwrap();
    let p5 = sk.point(8).unwrap();
    let ps1 = sk.point(9).unwrap();
    let ps3 = sk.point(11).unwrap();

    assert!(p0.distance(Point3::new(0.0, 0.0, 0.0)) < 1e-6);
    assert!((p0.distance(p1) - 60.0).abs() < 1e-6);
    assert!(p1.distance(p1b) < 1e-6, "coincident join mismatch");
    assert!(
        (p2.distance(p3) - 60.0).abs() < 1e-6,
        "equal length mismatch"
    );
    assert!((p4.distance(p5) - 40.0).abs() < 1e-6);
    assert!((p5.distance(ps3) - 60.0).abs() < 1e-6);
    assert!(pm1.z.abs() < 1e-6 && p2.z.abs() < 1e-6 && p3.z.abs() < 1e-6);
    assert!((pm2.x - 80.0).abs() < 1e-6 && (p4.x - 80.0).abs() < 1e-6);
    assert!((ps1.y - 100.0).abs() < 1e-6 && (ps3.y - 100.0).abs() < 1e-6);

    // Verify Arc 1 tangency at both ends and Arc 2 tangency at both ends.
    let arc1 = compute_arc3d_geometry(p1b, pm1, p2).unwrap();
    let t_run1 = (p1 - p0).normalized().unwrap();
    let t_run2 = (p3 - p2).normalized().unwrap();
    assert!(arc1.start_tangent.cross(t_run1).length() < 1e-6);
    assert!(arc1.end_tangent.cross(t_run2).length() < 1e-6);
    assert!((arc1.radius - 20.0).abs() < 1e-5);

    let arc2 = compute_arc3d_geometry(p3, pm2, p4).unwrap();
    let t_run3 = (p5 - p4).normalized().unwrap();
    assert!(arc2.start_tangent.cross(t_run2).length() < 1e-6);
    assert!(arc2.end_tangent.cross(t_run3).length() < 1e-6);
    assert!((arc2.radius - 20.0).abs() < 1e-5);

    // Verify Spline3D start tangent matches Run 3 (+Z) and chord angle with Run 1 is 45 deg.
    let t_spl = (ps1 - p5).normalized().unwrap();
    assert!(t_spl.cross(t_run3).length() < 1e-6);
    let chord_spl = (ps3 - p5).normalized().unwrap();
    let cos_ang = chord_spl.dot(t_run1);
    assert!((cos_ang - 45.0_f64.to_radians().cos()).abs() < 1e-6);

    // K0 bit-identical repeat solve.
    let mut sk2 = build_3d_tangent_bend_tube_sketch();
    let report2 = SketchSystem3::solve_sketch3d(&mut sk2, &SolveOptions::default()).unwrap();
    assert_eq!(report, report2);
    for (&pid, &pt) in &sk.points {
        let pt2 = sk2.point(pid).unwrap();
        assert_eq!(pt.x.to_bits(), pt2.x.to_bits());
        assert_eq!(pt.y.to_bits(), pt2.y.to_bits());
        assert_eq!(pt.z.to_bits(), pt2.z.to_bits());
    }

    // Lower connected Sketch3D to composite spine and verify direct sweep + hollow tube.
    let tol = Tolerance::default();
    let spine = lower_sketch3d_spine(&sk, tol).unwrap();
    assert_eq!(spine.curves.len(), 6);
    assert!(!spine.closed);
    assert!(spine.g1_smooth);
    // Expected length: 60 + 10*pi + 60 + 10*pi + 40 + spline_len (> 60)
    assert!(spine.total_length > 280.0);

    // 1. Solid circular sweep via sweep_along_curve(&spine.composite)
    let outer_r = 4.0;
    let solid = sweep_along_curve(
        &Profile::circle(outer_r),
        &spine.composite,
        SweepOptions::default(),
        tol,
    )
    .expect("sweep_along_curve on Sketch3D composite spine");
    validate(&solid).expect("solid sweep validates");
    let mesh = tessellate(&solid, tol).expect("tessellate solid sweep");
    assert!(is_closed(&mesh), "solid sweep mesh must be watertight");
    let expected_solid_vol = PI * outer_r * outer_r * spine.total_length;
    let actual_solid_vol = mesh_volume(&mesh);
    assert!(
        ((actual_solid_vol - expected_solid_vol) / expected_solid_vol).abs() < 0.03,
        "solid sweep volume mismatch: actual={actual_solid_vol}, expected={expected_solid_vol}"
    );

    // 2. Hollow tube sweep via sweep_hollow_tube(&spine.composite)
    let inner_r = 2.5;
    let tube = sweep_hollow_tube(
        outer_r,
        inner_r,
        &spine.composite,
        SweepOptions::default(),
        tol,
    )
    .expect("sweep_hollow_tube on Sketch3D composite spine");
    validate(&tube).expect("hollow tube validates");
    let tube_mesh = tessellate(&tube, tol).expect("tessellate hollow tube");
    assert!(is_closed(&tube_mesh), "hollow tube mesh must be watertight");
    let expected_tube_vol = PI * (outer_r * outer_r - inner_r * inner_r) * spine.total_length;
    let actual_tube_vol = mesh_volume(&tube_mesh);
    assert!(
        ((actual_tube_vol - expected_tube_vol) / expected_tube_vol).abs() < 0.03,
        "hollow tube volume mismatch: actual={actual_tube_vol}, expected={expected_tube_vol}"
    );

    // Wrapper entrypoints agree.
    let tube_via_wrapper =
        sweep_hollow_tube_along_sketch3d(outer_r, inner_r, &sk, SweepOptions::default(), tol)
            .expect("wrapper hollow tube");
    validate(&tube_via_wrapper).expect("wrapper hollow tube validates");
}

#[test]
fn solved_3d_sketch_drives_spatial_weldment_frame_with_miter_joints() {
    // 3-member 3D L-frame with upright post built from a constrained Sketch3D:
    //   m0: (0,0,0) -> (200,0,0) along +X
    //   m1: (200,0,0) -> (200,150,0) along +Y
    //   m2: (200,150,0) -> (200,150,120) along +Z
    let mut sk = Sketch3D::new();
    let p0 = sk.add_point(Point3::new(0.0, 0.0, 0.0)).unwrap();
    let p1 = sk.add_point(Point3::new(195.0, 3.0, -2.0)).unwrap();
    let p2 = sk.add_point(Point3::new(202.0, 145.0, 4.0)).unwrap();
    let p3 = sk.add_point(Point3::new(198.0, 152.0, 115.0)).unwrap();

    let e0 = sk.add_line(p0, p1).unwrap();
    let e1 = sk.add_line(p1, p2).unwrap();
    let e2 = sk.add_line(p2, p3).unwrap();

    sk.add_constraint(Sketch3DConstraint::Fixed {
        point: p0,
        target: Point3::new(0.0, 0.0, 0.0),
    })
    .unwrap();
    sk.add_constraint(Sketch3DConstraint::AlongAxis {
        line: e0,
        axis: Axis3D::X,
    })
    .unwrap();
    sk.add_constraint(Sketch3DConstraint::Distance {
        a: p0,
        b: p1,
        value: 200.0,
    })
    .unwrap();
    sk.add_constraint(Sketch3DConstraint::AlongAxis {
        line: e1,
        axis: Axis3D::Y,
    })
    .unwrap();
    sk.add_constraint(Sketch3DConstraint::Distance {
        a: p1,
        b: p2,
        value: 150.0,
    })
    .unwrap();
    sk.add_constraint(Sketch3DConstraint::AlongAxis {
        line: e2,
        axis: Axis3D::Z,
    })
    .unwrap();
    sk.add_constraint(Sketch3DConstraint::Distance {
        a: p2,
        b: p3,
        value: 120.0,
    })
    .unwrap();

    let report = SketchSystem3::solve_sketch3d(&mut sk, &SolveOptions::default()).unwrap();
    assert_eq!(report.status, ConstraintStatus::WellConstrained);
    assert!(report.residual <= 1e-9);

    let tol = Tolerance::default();
    let segs = lower_sketch3d_weldment_segments(&sk, tol).unwrap();
    assert_eq!(segs.len(), 3);
    assert!((segs[0].length - 200.0).abs() < 1e-6);
    assert!((segs[1].length - 150.0).abs() < 1e-6);
    assert!((segs[2].length - 120.0).abs() < 1e-6);

    let make_member =
        |name: &str, seg: &cadio_kernel::sketch3d_wire::Sketch3DWeldSegment| WeldMemberParams {
            profile_spec: "RHS 20x20".to_owned(),
            start: [seg.start.x, seg.start.y, seg.start.z],
            end: [seg.end.x, seg.end.y, seg.end.z],
            extend_start_mm: 0.0,
            extend_end_mm: 0.0,
            roll_deg: 0.0,
            x_axis: None,
            is_plate: false,
            points: vec![[-10.0, -10.0], [10.0, -10.0], [10.0, 10.0], [-10.0, 10.0]],
            arcs: Vec::new(),
            holes: Vec::new(),
            circle_radius: None,
            inner_radius: None,
            name: Some(name.to_owned()),
        };

    let mut m0 = make_member("rail_x", &segs[0]);
    let mut m1 = make_member("rail_y", &segs[1]);
    let m2 = make_member("post_z", &segs[2]);

    // Apply required miter extensions at the m0-m1 90-degree corner.
    let ([a_s, a_e], pad_a, [b_s, b_e], pad_b) =
        required_miter_stock_extensions(&m0, &m1).expect("miter extensions");
    if a_s {
        m0.extend_start_mm = pad_a;
    }
    if a_e {
        m0.extend_end_mm = pad_a;
    }
    if b_s {
        m1.extend_start_mm = pad_b;
    }
    if b_e {
        m1.extend_end_mm = pad_b;
    }

    let b0_raw = build_weld_member_body(&m0, tol).expect("build m0");
    let b1_raw = build_weld_member_body(&m1, tol).expect("build m1");
    let b2 = build_weld_member_body(&m2, tol).expect("build m2");
    let (b0, b1_opt) = trim_miter_pair_from_members(&b0_raw, &m0, &b1_raw, &m1, None, true, tol)
        .expect("miter trim m0/m1");
    let b1 = b1_opt.expect("trim_both produces trimmed target");

    for (label, body) in [("m0", &b0), ("m1", &b1), ("m2", &b2)] {
        validate(body).unwrap_or_else(|e| panic!("{label} failed validate(): {e:?}"));
        let mesh = tessellate(body, tol).expect("tessellate member");
        assert!(is_closed(&mesh), "{label} mesh must be watertight");
    }

    let meas_z = measure_cut_member(&b2, Vector3::new(0.0, 0.0, 1.0), tol).expect("measure m2");
    assert!((meas_z.cut_length_mm - 120.0).abs() < 1e-3);
}

#[test]
fn conflicts_redundancies_collinear_arcs_and_disconnected_chains_refuse_explicitly() {
    // 1. Conflicting distances on a fixed segment -> Inconsistent naming exact constraint indices.
    let mut conflict = SketchSystem3::new();
    let p0 = conflict.add_point(0.0, 0.0, 0.0).unwrap();
    let p1 = conflict.add_point(50.0, 0.0, 0.0).unwrap();
    let c0 = conflict.fix_point(p0, Point3::new(0.0, 0.0, 0.0)).unwrap();
    let c1 = conflict.fix_point(p1, Point3::new(50.0, 0.0, 0.0)).unwrap();
    let c2 = conflict.distance(p0, p1, 80.0).unwrap();
    let rep = conflict.solve(&SolveOptions::default()).unwrap();
    match rep.status {
        ConstraintStatus::Inconsistent {
            residual,
            conflicting_constraints,
        } => {
            assert!(residual > 1.0);
            assert!(
                conflicting_constraints.contains(&c2),
                "conflicting set should include distance constraint {c2}: {conflicting_constraints:?}"
            );
            assert!(
                conflicting_constraints.contains(&c0) || conflicting_constraints.contains(&c1),
                "conflicting set should include pinned endpoint(s): {conflicting_constraints:?}"
            );
        }
        other => panic!("expected Inconsistent, got {other:?}"),
    }

    // 2. Redundant constraint on a fully constrained frame -> OverConstrained naming the duplicate.
    let mut redundant = build_3d_rectangular_frame();
    let extra = redundant.along_axis(2, Axis3D::X).unwrap();
    let rep_red = redundant.solve(&SolveOptions::default()).unwrap();
    match rep_red.status {
        ConstraintStatus::OverConstrained {
            redundant_constraints,
        } => {
            assert!(rep_red.residual <= 1e-9);
            assert!(!redundant_constraints.is_empty());
            assert!(
                redundant_constraints.contains(&extra) || redundant_constraints.contains(&6),
                "expected redundant parallel/along_axis constraint, got {redundant_constraints:?}"
            );
        }
        other => panic!("expected OverConstrained, got {other:?}"),
    }

    // 3. Collinear 3-point arc refuses upfront.
    let mut collinear = SketchSystem3::new();
    let a = collinear.add_point(0.0, 0.0, 0.0).unwrap();
    let b = collinear.add_point(10.0, 0.0, 0.0).unwrap();
    let c = collinear.add_point(20.0, 0.0, 0.0).unwrap();
    assert!(collinear.add_arc(a, b, c).is_err());

    // 4. Disconnected chain refuses lower_sketch3d_spine with KernelError::Degenerate.
    let mut disconnected = Sketch3D::new();
    let d0 = disconnected.add_point(Point3::new(0.0, 0.0, 0.0)).unwrap();
    let d1 = disconnected.add_point(Point3::new(20.0, 0.0, 0.0)).unwrap();
    let d2 = disconnected
        .add_point(Point3::new(50.0, 10.0, 0.0))
        .unwrap();
    let d3 = disconnected
        .add_point(Point3::new(70.0, 10.0, 0.0))
        .unwrap();
    disconnected.add_line(d0, d1).unwrap();
    disconnected.add_line(d2, d3).unwrap();
    assert!(matches!(
        lower_sketch3d_spine(&disconnected, Tolerance::default()),
        Err(KernelError::Degenerate { .. })
    ));
    assert!(matches!(
        sweep_along_sketch3d(
            &Profile::circle(2.0),
            &disconnected,
            SweepOptions::default(),
            Tolerance::default(),
        ),
        Err(KernelError::Degenerate { .. })
    ));

    // 5. Branching T-joint refuses single sweep spine, but lowers cleanly for spatial weldments.
    let mut branch = Sketch3D::new();
    let b0 = branch.add_point(Point3::new(0.0, 0.0, 0.0)).unwrap();
    let b1 = branch.add_point(Point3::new(30.0, 0.0, 0.0)).unwrap();
    let b2 = branch.add_point(Point3::new(60.0, 0.0, 0.0)).unwrap();
    let b3 = branch.add_point(Point3::new(30.0, 40.0, 0.0)).unwrap();
    branch.add_line(b0, b1).unwrap();
    branch.add_line(b1, b2).unwrap();
    branch.add_line(b1, b3).unwrap();
    assert!(matches!(
        lower_sketch3d_spine(&branch, Tolerance::default()),
        Err(KernelError::Degenerate { .. })
    ));
    let weld_segs = lower_sketch3d_weldment_segments(&branch, Tolerance::default()).unwrap();
    assert_eq!(weld_segs.len(), 3);
}
