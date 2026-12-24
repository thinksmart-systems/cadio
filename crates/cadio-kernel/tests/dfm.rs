#![allow(clippy::expect_used, reason = "test fixtures")]

use cadio_kernel::Limit;
use cadio_kernel::capability::BooleanOperation;
use cadio_kernel::dfm::{
    CncConfig, evaluate_cnc_machinability, evaluate_overhang, max_pocket_aspect_ratio,
    min_internal_fillet, no_undercuts,
};
use cadio_kernel::extrude::extrude_on;
use cadio_kernel::solid_boolean::combine_bodies;
use cadio_model::{
    Body, BodyKind, Face, Plane, Point2, Point3, Profile, Segment, Sense, SurfaceDef, Tolerance,
    Turn, Vector3,
};

fn tol() -> Tolerance {
    Tolerance::default()
}

fn polygon_profile(pts: &[(f64, f64)]) -> Profile {
    let points: Vec<Point2> = pts.iter().map(|&(x, y)| Point2::new(x, y)).collect();
    Profile::polyline(&points).expect("valid polygon profile")
}

fn rect_profile(x0: f64, y0: f64, x1: f64, y1: f64) -> Profile {
    polygon_profile(&[(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
}

/// Rounded rectangle profile (CCW) with quarter-circle corner arcs of radius `r`.
fn rounded_rect_profile(x0: f64, y0: f64, x1: f64, y1: f64, r: f64) -> Profile {
    Profile::from_segments(vec![
        Segment::Line {
            from: Point2::new(x0 + r, y0),
            to: Point2::new(x1 - r, y0),
        },
        Segment::Arc {
            centre: Point2::new(x1 - r, y0 + r),
            radius: r,
            from: Point2::new(x1 - r, y0),
            to: Point2::new(x1, y0 + r),
            turn: Turn::Ccw,
        },
        Segment::Line {
            from: Point2::new(x1, y0 + r),
            to: Point2::new(x1, y1 - r),
        },
        Segment::Arc {
            centre: Point2::new(x1 - r, y1 - r),
            radius: r,
            from: Point2::new(x1, y1 - r),
            to: Point2::new(x1 - r, y1),
            turn: Turn::Ccw,
        },
        Segment::Line {
            from: Point2::new(x1 - r, y1),
            to: Point2::new(x0 + r, y1),
        },
        Segment::Arc {
            centre: Point2::new(x0 + r, y1 - r),
            radius: r,
            from: Point2::new(x0 + r, y1),
            to: Point2::new(x0, y1 - r),
            turn: Turn::Ccw,
        },
        Segment::Line {
            from: Point2::new(x0, y1 - r),
            to: Point2::new(x0, y0 + r),
        },
        Segment::Arc {
            centre: Point2::new(x0 + r, y0 + r),
            radius: r,
            from: Point2::new(x0, y0 + r),
            to: Point2::new(x0 + r, y0),
            turn: Turn::Ccw,
        },
    ])
}

/// Plane on XZ (x_axis = +X, normal = -Y => y_axis = normal x x_axis = +Z).
fn xz_plane() -> Plane {
    Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, -1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    )
}

/// Plane on YZ (x_axis = +Y, normal = +X => y_axis = normal x x_axis = +Z).
fn yz_plane() -> Plane {
    Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
    )
}

fn xy_plane_at(z: f64) -> Plane {
    Plane::new(
        Point3::new(0.0, 0.0, z),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    )
}

fn extrude_z(profile: &Profile, height: f64) -> Body {
    extrude_plane(profile, xy_plane_at(0.0), height)
}

fn extrude_plane(profile: &Profile, plane: Plane, height: f64) -> Body {
    let half = height * 0.5;
    let shifted = Plane::new(
        plane.origin + plane.normal * half,
        plane.normal,
        plane.x_axis,
    );
    extrude_on(
        profile,
        shifted,
        Limit::offset(half),
        Limit::offset(half),
        tol(),
    )
    .expect("extrude_plane")
}

fn cut_body(stock: &Body, tool: &Body) -> Body {
    combine_bodies(stock, tool, BooleanOperation::Removal, tol()).expect("boolean removal")
}

fn find_slanted_down_face(body: &Body) -> Option<cadio_model::EntityId> {
    let faces: Vec<&Face> = body.shells.iter().flat_map(|s| &s.faces).collect();
    for face in faces {
        if let Some(SurfaceDef::Plane { normal, .. }) = body.surface(face.surface) {
            let n = normal.normalized()?;
            let outward = match face.sense {
                Sense::Forward => n,
                Sense::Reversed => n * -1.0,
            };
            if outward.z < -0.1 && outward.z > -0.99 {
                return Some(face.id);
            }
        }
    }
    None
}

#[test]
fn overhang_45_deg_chamfer_passes_and_excludes_build_plate() {
    // 2D profile in XZ: bottom at z=0, 45° outward overhang from (10,0) to (20,10), vertical to z=20.
    let profile = polygon_profile(&[
        (0.0, 0.0),
        (10.0, 0.0),
        (20.0, 10.0),
        (20.0, 20.0),
        (0.0, 20.0),
    ]);
    let body = extrude_plane(&profile, xz_plane(), 15.0);

    let report = evaluate_overhang(&body, Vector3::new(0.0, 0.0, 1.0), 45.0, tol())
        .expect("evaluate_overhang");

    assert!(
        (report.worst_overhang_deg - 45.0).abs() < 0.1,
        "expected ~45.0 deg overhang, got {}",
        report.worst_overhang_deg
    );
    assert!(
        report.offending_faces.is_empty(),
        "45-deg chamfer and build-plate bottom face must pass 45-deg limit, got {:?}",
        report.offending_faces
    );
}

#[test]
fn overhang_60_deg_cantilever_fails_naming_exact_face_id() {
    // Cantilever slope from (10, 10) to (20, 10 + 10/sqrt(3)):
    // dx = 10, dz = 10/sqrt(3) => angle from vertical = 60.0 degrees.
    let dz = 10.0 / 3.0_f64.sqrt();
    let profile = polygon_profile(&[
        (0.0, 0.0),
        (10.0, 0.0),
        (10.0, 10.0),
        (20.0, 10.0 + dz),
        (20.0, 22.0),
        (0.0, 22.0),
    ]);
    let body = extrude_plane(&profile, xz_plane(), 15.0);
    let expected_face = find_slanted_down_face(&body).expect("slanted cantilever face");

    let report = evaluate_overhang(&body, Vector3::new(0.0, 0.0, 1.0), 45.0, tol())
        .expect("evaluate_overhang");

    assert!(
        (report.worst_overhang_deg - 60.0).abs() < 0.1,
        "expected ~60.0 deg overhang, got {}",
        report.worst_overhang_deg
    );
    assert_eq!(
        report.offending_faces,
        vec![expected_face],
        "only the 60-deg cantilever face should be flagged"
    );
}

#[test]
fn overhang_horizontal_cylinder_detects_bottom_arc_closed_form() {
    let circle = Profile::circle(5.0);
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 10.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
    );
    let body = extrude_plane(&circle, plane, 20.0);

    let report = evaluate_overhang(&body, Vector3::new(0.0, 0.0, 1.0), 45.0, tol())
        .expect("evaluate_overhang");

    assert!(
        (report.worst_overhang_deg - 90.0).abs() < 0.1,
        "bottom of horizontal cylinder should report ~90 deg overhang, got {}",
        report.worst_overhang_deg
    );
    assert!(!report.offending_faces.is_empty());
}

#[test]
fn cnc_min_internal_fillet_sharp_pocket_fails_and_filleted_pocket_passes() {
    let stock = extrude_z(&rect_profile(0.0, 0.0, 40.0, 40.0), 20.0);

    // 1. Sharp 90-degree rectangular pocket cut from z=10..25.
    let sharp_tool = extrude_plane(
        &rect_profile(10.0, 10.0, 30.0, 30.0),
        xy_plane_at(10.0),
        15.0,
    );
    let sharp_pocket = cut_body(&stock, &sharp_tool);

    let sharp_violations =
        min_internal_fillet(&sharp_pocket, 2.0, Vector3::new(0.0, 0.0, 1.0), tol())
            .expect("min_internal_fillet sharp");
    assert!(
        sharp_violations.len() >= 4,
        "expected >= 4 sharp concave corner violations, got {:?}",
        sharp_violations
    );
    assert!(
        sharp_violations
            .iter()
            .all(|v| v.edge.is_some() && v.measured_radius == 0.0),
        "sharp corners must report edge id and measured_radius == 0.0"
    );

    // 2. Filleted pocket (R = 3.0 mm) passes min_radius = 2.0 mm, fails min_radius = 4.0 mm.
    let rounded_tool = extrude_plane(
        &rounded_rect_profile(10.0, 10.0, 30.0, 30.0, 3.0),
        xy_plane_at(10.0),
        15.0,
    );
    let filleted_pocket = cut_body(&stock, &rounded_tool);

    let pass_violations =
        min_internal_fillet(&filleted_pocket, 2.0, Vector3::new(0.0, 0.0, 1.0), tol())
            .expect("min_internal_fillet filleted pass");
    assert!(
        pass_violations.is_empty(),
        "R=3.0 mm filleted pocket must pass min_radius=2.0 mm, got {:?}",
        pass_violations
    );

    let fail_small_fillet =
        min_internal_fillet(&filleted_pocket, 4.0, Vector3::new(0.0, 0.0, 1.0), tol())
            .expect("min_internal_fillet filleted fail");
    assert!(
        fail_small_fillet.len() >= 4,
        "R=3.0 mm filleted pocket must fail min_radius=4.0 mm, got {:?}",
        fail_small_fillet
    );
    assert!(
        fail_small_fillet
            .iter()
            .all(|v| v.face.is_some() && (v.measured_radius - 3.0).abs() < 1e-3),
        "small fillet violations must report face id and measured_radius ~ 3.0"
    );
}

#[test]
fn cnc_no_undercuts_tslot_fails_3axis_and_passes_accessible_setup() {
    // T-slot block extruded along X (length 20), with inverted-T cutout in YZ plane:
    // outer width Y in [0, 30], height Z in [0, 20];
    // top neck Y in [12, 18], Z in [14, 20];
    // lower wide chamber Y in [6, 24], Z in [6, 14].
    let tslot_profile = polygon_profile(&[
        (0.0, 0.0),
        (30.0, 0.0),
        (30.0, 20.0),
        (18.0, 20.0),
        (18.0, 14.0),
        (24.0, 14.0),
        (24.0, 6.0),
        (6.0, 6.0),
        (6.0, 14.0),
        (12.0, 14.0),
        (12.0, 20.0),
        (0.0, 20.0),
    ]);
    let tslot = extrude_plane(&tslot_profile, yz_plane(), 20.0);

    // Single 3-axis setup from +Z: T-slot ceiling & recessed walls are undercuts.
    let single_z = no_undercuts(&tslot, &[Vector3::new(0.0, 0.0, 1.0)], tol())
        .expect("no_undercuts single +Z");
    assert!(
        !single_z.is_empty(),
        "T-slot must fail 3-axis +Z undercut check"
    );

    // Multi-setup [+Z, -Z, +X]: every non-datum face is accessible (open T-slot ends along +X).
    let multi = no_undercuts(
        &tslot,
        &[
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(0.0, 0.0, -1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ],
        tol(),
    )
    .expect("no_undercuts multi-setup");
    assert!(
        multi.is_empty(),
        "open-ended T-slot must pass multi-setup [+Z, -Z, +X], got {:?}",
        multi
    );

    // Two-sided pocketed part: fails [+Z] alone, passes [+Z, -Z].
    let stock = extrude_z(&rect_profile(0.0, 0.0, 40.0, 40.0), 20.0);
    let bottom_tool = extrude_plane(
        &rect_profile(12.0, 12.0, 28.0, 28.0),
        xy_plane_at(-2.0),
        8.0,
    );
    let two_sided = cut_body(&stock, &bottom_tool);

    let one_setup =
        no_undercuts(&two_sided, &[Vector3::new(0.0, 0.0, 1.0)], tol()).expect("single setup");
    assert!(
        !one_setup.is_empty(),
        "bottom pocket must be flagged under single +Z setup"
    );
    let two_setup = no_undercuts(
        &two_sided,
        &[Vector3::new(0.0, 0.0, 1.0), Vector3::new(0.0, 0.0, -1.0)],
        tol(),
    )
    .expect("two-sided setup");
    assert!(
        two_setup.is_empty(),
        "two-sided part must pass [+Z, -Z] setup, got {:?}",
        two_setup
    );
}

#[test]
fn cnc_max_pocket_aspect_ratio_deep_narrow_slot_fails() {
    let stock = extrude_z(&rect_profile(0.0, 0.0, 40.0, 40.0), 30.0);
    // Deep narrow pocket: 4 mm wide x 20 mm long x 20 mm deep => aspect ratio 5.0:1.
    let slot_tool = extrude_plane(
        &rect_profile(18.0, 10.0, 22.0, 30.0),
        xy_plane_at(10.0),
        25.0,
    );
    let slotted = cut_body(&stock, &slot_tool);

    let violations = max_pocket_aspect_ratio(&slotted, 3.0, Vector3::new(0.0, 0.0, 1.0), tol())
        .expect("max_pocket_aspect_ratio fail");
    assert!(
        !violations.is_empty(),
        "20mm deep x 4mm wide pocket (5:1) must fail 3:1 aspect ratio limit"
    );
    assert!(
        (violations[0].aspect_ratio - 5.0).abs() < 0.1,
        "expected ~5.0 aspect ratio, got {}",
        violations[0].aspect_ratio
    );

    let pass = max_pocket_aspect_ratio(&slotted, 6.0, Vector3::new(0.0, 0.0, 1.0), tol())
        .expect("max_pocket_aspect_ratio pass");
    assert!(
        pass.is_empty(),
        "5:1 pocket must pass 6:1 limit, got {:?}",
        pass
    );

    // Combined evaluator sanity check.
    let report = evaluate_cnc_machinability(
        &slotted,
        &CncConfig {
            min_internal_fillet: Some(1.0),
            tool_axes: vec![Vector3::new(0.0, 0.0, 1.0)],
            max_pocket_aspect_ratio: Some(3.0),
        },
        tol(),
    )
    .expect("evaluate_cnc_machinability");
    assert!(!report.is_clean());
    assert!(!report.fillet_violations.is_empty());
    assert!(report.undercut_violations.is_empty());
    assert!(!report.pocket_aspect_violations.is_empty());
}

#[test]
fn cnc_max_pocket_aspect_ratio_refuses_sheet_body() {
    let mut sheet = extrude_z(&rect_profile(0.0, 0.0, 20.0, 20.0), 10.0);
    sheet.kind = BodyKind::Sheet;
    let err = max_pocket_aspect_ratio(&sheet, 3.0, Vector3::new(0.0, 0.0, 1.0), tol())
        .expect_err("sheet body must be refused rather than silently returning empty violations");
    assert!(
        err.to_string().to_lowercase().contains("solid")
            || matches!(err, cadio_kernel::KernelError::Unsupported { .. }),
        "expected refusal error for sheet body, got {err:?}"
    );
}

#[test]
fn cnc_max_pocket_aspect_ratio_uses_filleted_corner_diameter() {
    // 20 mm x 20 mm pocket, 10 mm deep, with R=3.0 mm internal corner fillets (diameter = 6.0 mm):
    // effective aspect ratio is 10 / 6 ≈ 1.67:1 (not 10 / 20 = 0.5:1).
    let stock = extrude_z(&rect_profile(0.0, 0.0, 40.0, 40.0), 20.0);
    let rounded_tool = extrude_plane(
        &rounded_rect_profile(10.0, 10.0, 30.0, 30.0, 3.0),
        xy_plane_at(10.0),
        15.0,
    );
    let filleted_pocket = cut_body(&stock, &rounded_tool);

    let fail = max_pocket_aspect_ratio(&filleted_pocket, 1.0, Vector3::new(0.0, 0.0, 1.0), tol())
        .expect("max_pocket_aspect_ratio on R3 filleted pocket");
    assert!(
        !fail.is_empty(),
        "10mm-deep R3 filleted pocket (10/6 ≈ 1.67:1) must fail max_ratio=1.0"
    );
    assert!(
        (fail[0].min_width_or_diameter - 6.0).abs() < 1e-2,
        "expected corner diameter 6.0, got {}",
        fail[0].min_width_or_diameter
    );
    assert!(
        (fail[0].aspect_ratio - (10.0 / 6.0)).abs() < 0.05,
        "expected aspect ratio ~1.67, got {}",
        fail[0].aspect_ratio
    );

    let pass = max_pocket_aspect_ratio(&filleted_pocket, 2.0, Vector3::new(0.0, 0.0, 1.0), tol())
        .expect("max_pocket_aspect_ratio pass at 2.0");
    assert!(
        pass.is_empty(),
        "1.67:1 filleted pocket must pass max_ratio=2.0, got {:?}",
        pass
    );
}
