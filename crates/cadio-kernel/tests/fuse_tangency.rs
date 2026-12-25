//! Wave 12 P12.1 tests:
//! 1. Singular tangency SSI disambiguation (hyperbolic X-junction, elliptic TangentPoint, parabolic TangentLine)
//! 2. Normal-curvature tangent junction classification (`In`, `Out`, `OnShared`, `OnAntiShared`)
//! 3. `FuseOptions::fuzzy_tolerance` pre-boolean alignment
//! 4. `general_fuse_many` (connected components, balanced Union tree, ascending-volume Intersection, Removal)

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration test fixtures fail fast"
)]

use cadio_kernel::capability::BooleanOperation;
use cadio_kernel::classify::{TangentCellClass, classify_tangent_junction};
use cadio_kernel::fuse::{FuseOptions, general_fuse_many, general_fuse_with_options};
use cadio_kernel::mass;
use cadio_kernel::ssi::{SsiOutcome, intersect_surfaces};
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::validate::validate;
use cadio_kernel::{Limit, extrude_on};
use cadio_model::{
    Body, Domain, NurbsSurface, Plane, Point3, Profile, Sense, SurfaceDef, Tolerance, Vector3,
};

fn box_body(x0: f64, y0: f64, z0: f64, dx: f64, dy: f64, dz: f64) -> Body {
    let plane = Plane::new(
        Point3::new(x0 + dx * 0.5, y0 + dy * 0.5, z0 + dz * 0.5),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let profile = Profile::rectangle(dx, dy);
    extrude_on(
        &profile,
        plane,
        Limit::offset(dz * 0.5),
        Limit::offset(dz * 0.5),
        Tolerance::default(),
    )
    .unwrap()
}

/// Build a quadratic Bezier NURBS surface `z(x, y)` over `x, y in [-1, 1]` using exact
/// quadratic Bernstein control points for `f(u, v) = a * (2u - 1)^2 + b * (2v - 1)^2`.
fn quadratic_nurbs_patch(coeff_x: f64, coeff_y: f64) -> SurfaceDef {
    // For g(t) = (2t - 1)^2 on t in [0, 1], quadratic Bezier control values are [1, -1, 1].
    let gx = [1.0, -1.0, 1.0];
    let gy = [1.0, -1.0, 1.0];
    let mut control = Vec::with_capacity(3);
    for (i, &cx) in gx.iter().enumerate() {
        let x = -1.0 + (i as f64);
        let mut row = Vec::with_capacity(3);
        for (j, &cy) in gy.iter().enumerate() {
            let y = -1.0 + (j as f64);
            let z = coeff_x * cx + coeff_y * cy;
            row.push(Point3::new(x, y, z));
        }
        control.push(row);
    }
    let knots = vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    let weights = vec![vec![1.0; 3]; 3];
    let nurbs = NurbsSurface::new(2, 2, control, weights, knots.clone(), knots).unwrap();
    SurfaceDef::Nurbs(Box::new(nurbs))
}

#[test]
fn ssi_disambiguates_hyperbolic_x_junction_without_branch_jumping() {
    let tol = Tolerance::default();
    // Saddle z = x^2 - y^2 intersected with z = 0: tangent at (0, 0, 0) with H = diag(2, -2).
    // Should produce two crossing branches along y = x and y = -x.
    let saddle = quadratic_nurbs_patch(1.0, -1.0);
    let plane = SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
    };
    let dom_uv = Domain::new(0.0, 1.0, 0.0, 1.0);
    let dom_plane = Domain::new(-1.0, 1.0, -1.0, 1.0);
    let outcome = intersect_surfaces(&saddle, dom_uv, &plane, dom_plane, tol).unwrap();
    match outcome {
        SsiOutcome::Transverse { branches } => {
            assert_eq!(
                branches.len(),
                2,
                "hyperbolic X-junction must yield 2 clean crossing branches, got {}",
                branches.len()
            );
            for branch in &branches {
                assert!(
                    branch.max_error < 1e-4,
                    "branch max_error {} too high",
                    branch.max_error
                );
                // Verify each branch stays on one diagonal (x ≈ y or x ≈ -y) without branch-jumping.
                let p0 = branch.curve_3d.point_at(0.0);
                let p1 = branch.curve_3d.point_at(1.0);
                let same_diag = (p0.x - p0.y).abs() < 1e-3 && (p1.x - p1.y).abs() < 1e-3;
                let anti_diag = (p0.x + p0.y).abs() < 1e-3 && (p1.x + p1.y).abs() < 1e-3;
                assert!(
                    same_diag || anti_diag,
                    "branch jumped diagonals: p0={p0:?}, p1={p1:?}"
                );
            }
        }
        other => panic!("expected Transverse X-junction, got {other:?}"),
    }
}

#[test]
fn ssi_disambiguates_elliptic_tangent_point_and_parabolic_tangent_line() {
    let tol = Tolerance::default();
    let plane = SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
    };
    let dom_uv = Domain::new(0.0, 1.0, 0.0, 1.0);
    let dom_plane = Domain::new(-1.0, 1.0, -1.0, 1.0);

    // Elliptic paraboloid z = x^2 + y^2: l1*l2 > 0 -> isolated TangentPoint at (0, 0, 0).
    let bowl = quadratic_nurbs_patch(1.0, 1.0);
    let elliptic = intersect_surfaces(&bowl, dom_uv, &plane, dom_plane, tol).unwrap();
    match elliptic {
        SsiOutcome::TangentPoint { point, normal } => {
            assert!(point.distance(Point3::new(0.0, 0.0, 0.0)) < 1e-5);
            assert!(normal.z.abs() > 0.999);
        }
        other => panic!("expected TangentPoint for elliptic paraboloid, got {other:?}"),
    }

    // Parabolic cylinder z = x^2: l1 > 0, l2 = 0 -> TangentLine along y-axis.
    let trough = quadratic_nurbs_patch(1.0, 0.0);
    let parabolic = intersect_surfaces(&trough, dom_uv, &plane, dom_plane, tol).unwrap();
    match parabolic {
        SsiOutcome::TangentLine { origin, direction } => {
            assert!(origin.z.abs() < 1e-5);
            assert!(
                direction.y.abs() > 0.99,
                "expected y-axis tangent line, got {direction:?}"
            );
        }
        other => panic!("expected TangentLine for parabolic trough, got {other:?}"),
    }
}

#[test]
fn classify_tangent_junction_normal_curvature_cases() {
    let tol = Tolerance::default();
    let plane = SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
    };
    let bowl_up = quadratic_nurbs_patch(1.0, 1.0);
    let bowl_down = quadratic_nurbs_patch(-1.0, -1.0);
    let dir = Vector3::new(1.0, 0.0, 0.0);

    // Same outward normal (+z): bowl_up curves toward +z (kappa > 0) vs plane (kappa = 0) -> Out.
    let c_out = classify_tangent_junction(
        &bowl_up,
        (0.5, 0.5),
        Sense::Forward,
        &plane,
        (0.0, 0.0),
        Sense::Forward,
        dir,
        tol,
    );
    assert_eq!(c_out, Some(TangentCellClass::Out));

    // Same outward normal (+z): bowl_down curves toward -z (kappa < 0) vs plane (kappa = 0) -> In.
    let c_in = classify_tangent_junction(
        &bowl_down,
        (0.5, 0.5),
        Sense::Forward,
        &plane,
        (0.0, 0.0),
        Sense::Forward,
        dir,
        tol,
    );
    assert_eq!(c_in, Some(TangentCellClass::In));

    // Same surface & same sense -> OnShared.
    let c_shared = classify_tangent_junction(
        &bowl_up,
        (0.5, 0.5),
        Sense::Forward,
        &bowl_up,
        (0.5, 0.5),
        Sense::Forward,
        dir,
        tol,
    );
    assert_eq!(c_shared, Some(TangentCellClass::OnShared));

    // Same surface & opposite sense -> OnAntiShared.
    let c_anti = classify_tangent_junction(
        &plane,
        (0.0, 0.0),
        Sense::Forward,
        &plane,
        (0.0, 0.0),
        Sense::Reversed,
        dir,
        tol,
    );
    assert_eq!(c_anti, Some(TangentCellClass::OnAntiShared));
}

#[test]
fn fuzzy_tolerance_aligns_near_coplanar_boxes() {
    let tol = Tolerance::default();
    assert_eq!(FuseOptions::default().fuzzy_tolerance, None);

    // Two overlapping boxes with side faces offset by 5e-3 (larger than tol.linear(), smaller than fuzzy_tolerance = 1e-2).
    let a = box_body(0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
    let b = box_body(0.005, 0.005, 5.0, 9.995, 9.995, 10.0);

    let opts = FuseOptions {
        fuzzy_tolerance: Some(1e-2),
        ..FuseOptions::default()
    };
    let fused = general_fuse_with_options(&a, &b, BooleanOperation::Union, opts, tol)
        .expect("fuzzy union should align near-coplanar faces");
    validate(&fused.body).expect("fuzzy union body must be valid");
    let tris = tessellate(&fused.body, tol).unwrap();
    assert!(is_closed(&tris), "fuzzy union mesh must be closed");
    let vol = mass::volume(&fused.body);
    assert!(
        (vol - 1500.0).abs() < 5.0,
        "expected ~1500.0 volume after fuzzy alignment, got {vol}"
    );
}

#[test]
fn fuzzy_tolerance_aligns_near_coaxial_cylinders() {
    let tol = Tolerance::default();
    let cyl_a = extrude_on(
        &Profile::circle(5.0),
        Plane::new(
            Point3::new(0.0, 0.0, 5.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .unwrap();
    let cyl_b = extrude_on(
        &Profile::circle(5.004),
        Plane::new(
            Point3::new(0.002, 0.0, 10.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(5.0),
        Limit::offset(5.0),
        tol,
    )
    .unwrap();

    let opts = FuseOptions {
        fuzzy_tolerance: Some(1e-2),
        ..FuseOptions::default()
    };
    let fused = general_fuse_with_options(&cyl_a, &cyl_b, BooleanOperation::Union, opts, tol)
        .expect("fuzzy union should align near-coaxial cylinders");
    validate(&fused.body).expect("fuzzy coaxial cylinder union must be valid");
    let tris = tessellate(&fused.body, tol).unwrap();
    assert!(is_closed(&tris), "fuzzy cylinder mesh must be closed");
    let expected = std::f64::consts::PI * 25.0 * 15.0;
    let vol = mass::volume(&fused.body);
    assert!(
        (vol - expected).abs() < 5.0,
        "expected ~{expected} volume after coaxial alignment, got {vol}"
    );
}

#[test]
fn general_fuse_many_union_intersection_and_removal() {
    let tol = Tolerance::default();
    let opts = FuseOptions::default();

    // 4 overlapping boxes in a chain + 1 disjoint box -> 2 connected components.
    let b0 = box_body(0.0, 0.0, 0.0, 4.0, 4.0, 4.0);
    let b1 = box_body(2.0, 0.0, 0.0, 4.0, 4.0, 4.0);
    let b2 = box_body(4.0, 0.0, 0.0, 4.0, 4.0, 4.0);
    let b3 = box_body(6.0, 0.0, 0.0, 4.0, 4.0, 4.0);
    let b4 = box_body(20.0, 0.0, 0.0, 2.0, 2.0, 2.0);

    let union_res = general_fuse_many(
        &[&b0, &b1, &b2, &b3, &b4],
        BooleanOperation::Union,
        opts,
        tol,
    )
    .expect("multi-body union");
    validate(&union_res.body).expect("multi-body union must be valid");
    assert_eq!(
        union_res.body.shells.len(),
        2,
        "2 connected components -> 2 shells"
    );
    assert!(!union_res.journal.is_empty(), "journal must be populated");
    let expected_union_vol = 10.0 * 4.0 * 4.0 + 2.0 * 2.0 * 2.0;
    let actual_union_vol = mass::volume(&union_res.body);
    assert!(
        (actual_union_vol - expected_union_vol).abs() < 1e-2,
        "union vol = {actual_union_vol}, expected = {expected_union_vol}"
    );

    // Intersection of 3 overlapping boxes of different volumes.
    let i0 = box_body(0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
    let i1 = box_body(2.0, 2.0, 2.0, 6.0, 6.0, 6.0);
    let i2 = box_body(3.0, 3.0, 3.0, 2.0, 8.0, 8.0);
    let inter_res = general_fuse_many(&[&i0, &i1, &i2], BooleanOperation::Intersection, opts, tol)
        .expect("multi-body intersection");
    validate(&inter_res.body).expect("multi-body intersection must be valid");
    let inter_vol = mass::volume(&inter_res.body);
    // Overlap: x in [3, 5] (2), y in [3, 8] (5), z in [3, 8] (5) -> 50.0.
    assert!(
        (inter_vol - 50.0).abs() < 1e-2,
        "intersection vol = {inter_vol}, expected 50.0"
    );

    // Early empty exit on disjoint intersection.
    let empty_inter =
        general_fuse_many(&[&i0, &i1, &b4], BooleanOperation::Intersection, opts, tol);
    assert!(
        empty_inter.is_err(),
        "disjoint intersection must return Err early"
    );

    // Multi-body removal: i0 \ (b0, b1).
    let c0 = box_body(0.0, 0.0, 0.0, 2.0, 10.0, 10.0);
    let c1 = box_body(8.0, 0.0, 0.0, 2.0, 10.0, 10.0);
    let rem_res = general_fuse_many(&[&i0, &c0, &c1], BooleanOperation::Removal, opts, tol)
        .expect("multi-body removal");
    validate(&rem_res.body).expect("multi-body removal must be valid");
    let rem_vol = mass::volume(&rem_res.body);
    assert!(
        (rem_vol - 600.0).abs() < 1e-1,
        "removal vol = {rem_vol}, expected 600.0"
    );
}

#[test]
fn narrow_overlaps_larger_than_resolution_survive_on_either_side_of_the_rim() {
    use BooleanOperation::{Intersection, Removal, Union};
    let tol = Tolerance::default();
    let a = box_body(0., 0., 0., 10., 10., 10.);
    // An overlap thinner than 0.1% of the support face still has two distinct rims.
    for (b, added, shared) in [
        (box_body(9.999, 0., 0., 10., 10., 10.), 1000., 0.1),
        (
            box_body(0.005, 0.005, 5., 9.995, 9.995, 10.),
            9.995 * 9.995 * 10.,
            9.995 * 9.995 * 5.,
        ),
    ] {
        for (op, expected) in [
            (Union, 1000. + added - shared),
            (Intersection, shared),
            (Removal, 1000. - shared),
        ] {
            let result = cadio_kernel::fuse::general_fuse(&a, &b, op, tol).unwrap();
            validate(&result.body).unwrap();
            assert!(is_closed(&tessellate(&result.body, tol).unwrap()));
            let volume = mass::volume(&result.body);
            assert!(
                (volume - expected).abs() < 1e-7,
                "{op:?} {volume} expected {expected}"
            );
        }
    }
}

#[test]
fn common_sweeps_survive_cellular_booleans_and_round_on_their_original_axis() {
    use BooleanOperation::{Intersection, Removal, Union};
    use cadio_kernel::fillet::{convex_vertical_edges, fillet_vertical_edges};
    let t = Tolerance::default();
    let a = box_body(-10., -10., -2., 20., 20., 4.);
    let b = box_body(-5., -5., -2., 20., 20., 4.);
    for angle in [0.0, 37.0] {
        let a = a.rotated_about(cadio_model::Axis::X, angle);
        let b = b.rotated_about(cadio_model::Axis::X, angle);
        for (op, expected, convex) in [
            (Removal, 700.0, 5),
            (Intersection, 900.0, 4),
            (Union, 2300.0, 6),
        ] {
            let fused = cadio_kernel::fuse::general_fuse(&a, &b, op, t).unwrap();
            assert!(!fused.journal.is_empty());
            assert_eq!(
                fused.body.sweep.unwrap().plane,
                a.sweep.unwrap().plane,
                "{op:?}"
            );
            validate(&fused.body).unwrap();
            let edges = convex_vertical_edges(&fused.body);
            assert_eq!(edges.len(), convex);
            let rounded = fillet_vertical_edges(&fused.body, &edges, 0.5).unwrap();
            validate(&rounded).unwrap();
            assert!(is_closed(&tessellate(&rounded, t).unwrap()));
            let loss = convex as f64 * (1.0 - std::f64::consts::FRAC_PI_4);
            assert!((mass::volume(&rounded) - (expected - loss)).abs() < 1e-6);
        }
    }
    // A whole cap fills an inner loop in either operand order. Removing the
    // same tool instead must preserve that hole.
    let inner = box_body(-3., -3., -2., 6., 6., 4.);
    for (first, second) in [(&a, &inner), (&inner, &a)] {
        let joined = cadio_kernel::fuse::general_fuse(first, second, Union, t).unwrap();
        assert_eq!(joined.body.face_count(), 6);
        assert!(joined.body.sweep.is_some());
        assert!((mass::volume(&joined.body) - 1600.0).abs() < 1e-6);
    }
    let holed = cadio_kernel::fuse::general_fuse(&a, &inner, Removal, t).unwrap();
    assert!(holed.body.sweep.is_none());
    assert!((mass::volume(&holed.body) - 1456.0).abs() < 1e-6);
    // A pocket has no single sweep and must never borrow the stock's profile.
    let pocket = box_body(-3., -3., 0., 6., 6., 4.);
    let cut = cadio_kernel::fuse::general_fuse(&a, &pocket, Removal, t).unwrap();
    assert!(cut.body.sweep.is_none());
}

#[test]
fn a_short_diagonal_does_not_hide_an_unrelated_fillet_corner() {
    use cadio_kernel::fillet::{fillet_vertical_edges, vertical_edges};
    use cadio_model::Point2;

    let tolerance = Tolerance::default();
    // The diagonal fits into the tolerance box but exceeds its linear radius.
    let d = 5e-6;
    let profile = Profile::polyline(&[
        Point2::new(0., 0.),
        Point2::new(20., 0.),
        Point2::new(20., 20. - d),
        Point2::new(20. - d, 20.),
        Point2::new(0., 20.),
    ])
    .expect("clipped corner");
    let body = extrude_on(
        &profile,
        Plane::xy(),
        Limit::offset(2.),
        Limit::offset(2.),
        tolerance,
    )
    .expect("valid diagonal");
    validate(&body).expect("the chamfer exceeds linear resolution");
    assert!(d < body.tolerance.linear() && d.hypot(d) > body.tolerance.linear());
    let edge = vertical_edges(&body)
        .into_iter()
        .find(|id| {
            let vertex = body.edge(*id).expect("edge").vertices[0];
            let point = body.vertex(vertex).expect("corner").point;
            point.x == 0. && point.y == 0.
        })
        .expect("opposite corner");
    let rounded = fillet_vertical_edges(&body, &[edge], 1.).expect("unrelated fillet");
    validate(&rounded).expect("rounded solid");
    let expected = 4. * (400. - d * d / 2. - (1. - std::f64::consts::FRAC_PI_4));
    assert!((mass::volume(&rounded) - expected).abs() < 1e-8);
}

#[test]
fn transverse_planes_keep_linear_edges_across_successive_cuts() {
    let tolerance = Tolerance::default();
    let mut plate = box_body(-15., -10., -2., 30., 20., 4.);
    for x in [-9., 0., 9.] {
        let tool = box_body(x - 2., -2., -10., 4., 4., 20.);
        plate =
            cadio_kernel::fuse::general_fuse(&plate, &tool, BooleanOperation::Removal, tolerance)
                .unwrap()
                .body;
        validate(&plate).unwrap();
    }
    assert_eq!(plate.face_count(), 18);
    assert!(plate.edges.iter().all(|edge| matches!(
        plate.curve(edge.curve),
        Some(cadio_model::CurveDef::Line { .. })
    )));
    assert!((mass::volume(&plate) - 2208.).abs() < 1e-9);
    assert!(is_closed(&tessellate(&plate, tolerance).unwrap()));
}

#[test]
fn coplanar_hollow_boss_union_keeps_plate_top_and_inner_cap() {
    use std::f64::consts::PI;

    let tol = Tolerance::default();
    let cyl = |cx: f64, cy: f64, cz: f64, r: f64, h: f64| {
        let plane = Plane::new(
            Point3::new(cx, cy, cz),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        );
        extrude_on(
            &Profile::circle(r),
            plane,
            Limit::offset(h * 0.5),
            Limit::offset(h * 0.5),
            tol,
        )
        .unwrap()
    };

    let plate = box_body(-30., -20., -6., 60., 40., 12.);
    let through = cyl(-15.0, 0.0, 0.0, 3.3, 16.0);
    let bore_left = cyl(-15.0, 0.0, 4.0, 5.5, 8.0);
    let plate = cadio_kernel::fuse::general_fuse(&plate, &through, BooleanOperation::Removal, tol)
        .expect("left through")
        .body;
    let plate =
        cadio_kernel::fuse::general_fuse(&plate, &bore_left, BooleanOperation::Removal, tol)
            .expect("left bore")
            .body;

    let outer = cyl(15.0, 0.0, 13.0, 6.0, 14.0);
    let bore = cyl(15.0, 0.0, 13.0, 2.5, 16.0);
    let boss = cadio_kernel::fuse::general_fuse(&outer, &bore, BooleanOperation::Removal, tol)
        .expect("hollow boss")
        .body;

    let expected = 60.0 * 40.0 * 12.0 - PI * 3.3 * 3.3 * 6.0 - PI * 5.5 * 5.5 * 6.0
        + PI * (36.0 - 6.25) * 14.0;
    let expected_z6_area = 60.0 * 40.0 - PI * 5.5 * 5.5 - PI * (36.0 - 6.25);
    let expected_inner_cap = PI * 6.25;

    let check_body = |label: &str, body: &Body| {
        validate(body).expect("valid brep");
        let vol = mass::volume(body);
        assert!(
            (vol - expected).abs() < 1e-2,
            "{label} vol {vol} != {expected}"
        );
        let mesh = tessellate(body, tol).expect("tessellate");
        assert!(is_closed(&mesh), "{label} mesh must be closed");
        let mut z6_tri_area = 0.0;
        let mut inner_cap_area = 0.0;
        for tri in &mesh {
            let [p0, p1, p2] = [tri.a, tri.b, tri.c];
            if (p0.z - 6.0).abs() < 1e-4 && (p1.z - 6.0).abs() < 1e-4 && (p2.z - 6.0).abs() < 1e-4 {
                let e1 = Vector3::new(p1.x - p0.x, p1.y - p0.y, p1.z - p0.z);
                let e2 = Vector3::new(p2.x - p0.x, p2.y - p0.y, p2.z - p0.z);
                let a = 0.5 * e1.cross(e2).length();
                z6_tri_area += a;
                let cx = (p0.x + p1.x + p2.x) / 3.0;
                let cy = (p0.y + p1.y + p2.y) / 3.0;
                if ((cx - 15.0).powi(2) + cy.powi(2)).sqrt() < 2.5 {
                    inner_cap_area += a;
                }
            }
        }
        assert!(
            (z6_tri_area - expected_z6_area).abs() < 1.0,
            "{label} z=6 area {z6_tri_area} != {expected_z6_area}"
        );
        assert!(
            (inner_cap_area - expected_inner_cap).abs() < 0.5,
            "{label} inner cap {inner_cap_area} != {expected_inner_cap}"
        );
    };

    if let Ok(sb_body) =
        cadio_kernel::solid_boolean::combine_bodies(&plate, &boss, BooleanOperation::Union, tol)
    {
        check_body("solid_boolean", &sb_body);
    }

    let fused = cadio_kernel::fuse::general_fuse(&plate, &boss, BooleanOperation::Union, tol)
        .expect("fuse coplanar hollow boss union");
    check_body("fuse", &fused.body);
}

fn cyl_axis(centre: Point3, axis: Vector3, radius: f64, length: f64) -> Body {
    let axis = axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
    let (right, _) = cadio_model::CurveDef::basis(axis);
    extrude_on(
        &Profile::circle(radius),
        Plane::new(centre, axis, right),
        Limit::offset(length * 0.5),
        Limit::offset(length * 0.5),
        Tolerance::default(),
    )
    .unwrap()
}

/// A cylindrical shell split into two half-turn lateral faces at the periodic seam, with each cap
/// split into matching half-disks. Every face states its own parameter box.
fn seam_patched_cylinder(radius: f64, half_height: f64) -> Body {
    use cadio_model::{
        BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, Shell,
        SurfaceRef, Vertex,
    };
    use std::f64::consts::{PI, TAU};
    let tol = Tolerance::default();
    let id = EntityId::new;
    let a0 = Point3::new(0.0, radius, -half_height);
    let b0 = Point3::new(0.0, -radius, -half_height);
    let a1 = Point3::new(0.0, radius, half_height);
    let b1 = Point3::new(0.0, -radius, half_height);
    let vertices = vec![
        Vertex {
            id: id(1),
            point: a0,
            tolerance: tol,
        },
        Vertex {
            id: id(2),
            point: b0,
            tolerance: tol,
        },
        Vertex {
            id: id(3),
            point: a1,
            tolerance: tol,
        },
        Vertex {
            id: id(4),
            point: b1,
            tolerance: tol,
        },
    ];
    let arcs = |centre_z: f64| {
        vec![
            CurveDef::Circle {
                centre: Point3::new(0.0, 0.0, centre_z),
                normal: Vector3::new(0.0, 0.0, 1.0),
                radius,
                start: 0.0,
                span: PI,
            },
            CurveDef::Circle {
                centre: Point3::new(0.0, 0.0, centre_z),
                normal: Vector3::new(0.0, 0.0, 1.0),
                radius,
                start: 0.0,
                span: -PI,
            },
        ]
    };
    let mut curves = Vec::new();
    curves.extend(arcs(-half_height));
    curves.extend(arcs(half_height));
    for (from, to) in [(a0, a1), (b0, b1), (a1, b1), (a0, b0)] {
        curves.push(CurveDef::line(from, to));
    }
    let edges = vec![
        Edge {
            id: id(10),
            curve: CurveRef(0),
            vertices: [id(1), id(2)],
            tolerance: tol,
        },
        Edge {
            id: id(11),
            curve: CurveRef(1),
            vertices: [id(1), id(2)],
            tolerance: tol,
        },
        Edge {
            id: id(12),
            curve: CurveRef(2),
            vertices: [id(3), id(4)],
            tolerance: tol,
        },
        Edge {
            id: id(13),
            curve: CurveRef(3),
            vertices: [id(3), id(4)],
            tolerance: tol,
        },
        Edge {
            id: id(14),
            curve: CurveRef(4),
            vertices: [id(1), id(3)],
            tolerance: tol,
        },
        Edge {
            id: id(15),
            curve: CurveRef(5),
            vertices: [id(2), id(4)],
            tolerance: tol,
        },
        Edge {
            id: id(16),
            curve: CurveRef(6),
            vertices: [id(3), id(4)],
            tolerance: tol,
        },
        Edge {
            id: id(17),
            curve: CurveRef(7),
            vertices: [id(1), id(2)],
            tolerance: tol,
        },
    ];
    let face = |fid: u64, surface: usize, domain: Domain, loop_edges: Vec<(u64, Sense)>| Face {
        id: id(fid),
        surface: SurfaceRef(surface),
        sense: Sense::Forward,
        loops: vec![Loop {
            internal: false,
            split: None,
            coedges: loop_edges
                .into_iter()
                .map(|(edge, sense)| Coedge {
                    edge: id(edge),
                    sense,
                    pcurve: None,
                })
                .collect(),
        }],
        domain: Some(domain),
        tolerance: tol,
    };
    let faces = vec![
        face(
            20,
            0,
            Domain::new(0.0, PI, 0.0, 2.0 * half_height),
            vec![
                (10, Sense::Forward),
                (15, Sense::Forward),
                (12, Sense::Reversed),
                (14, Sense::Reversed),
            ],
        ),
        face(
            21,
            0,
            Domain::new(PI, TAU, 0.0, 2.0 * half_height),
            vec![
                (11, Sense::Reversed),
                (14, Sense::Forward),
                (13, Sense::Forward),
                (15, Sense::Reversed),
            ],
        ),
        face(
            22,
            1,
            Domain::new(-radius, radius, -radius, radius),
            vec![(16, Sense::Reversed), (12, Sense::Forward)],
        ),
        face(
            23,
            1,
            Domain::new(-radius, radius, -radius, radius),
            vec![(13, Sense::Reversed), (16, Sense::Forward)],
        ),
        face(
            24,
            2,
            Domain::new(-radius, radius, -radius, radius),
            vec![(17, Sense::Forward), (10, Sense::Reversed)],
        ),
        face(
            25,
            2,
            Domain::new(-radius, radius, -radius, radius),
            vec![(11, Sense::Forward), (17, Sense::Reversed)],
        ),
    ];
    let mut body = Body {
        id: id(100),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces,
        }],
        edges,
        vertices,
        surfaces: vec![
            SurfaceDef::Cylinder {
                origin: Point3::new(0.0, 0.0, -half_height),
                axis: Vector3::new(0.0, 0.0, 1.0),
                radius,
            },
            SurfaceDef::Plane {
                origin: Point3::new(0.0, 0.0, half_height),
                normal: Vector3::new(0.0, 0.0, 1.0),
            },
            SurfaceDef::Plane {
                origin: Point3::new(0.0, 0.0, -half_height),
                normal: Vector3::new(0.0, 0.0, -1.0),
            },
        ],
        curves,
        tolerance: tol,
    };
    cadio_kernel::pcurve::fill_pcurves(&mut body);
    body
}

#[test]
fn cylinder_tangent_to_box_face_closes_with_exact_volume() {
    use BooleanOperation::{Removal, Union};
    use std::f64::consts::PI;
    let tol = Tolerance::default();
    let stock = box_body(0.0, 0.0, 0.0, 10.0, 10.0, 10.0);
    let inside = cyl_axis(
        Point3::new(5.0, 5.0, 8.0),
        Vector3::new(1.0, 0.0, 0.0),
        2.0,
        4.0,
    );
    let outside = cyl_axis(
        Point3::new(5.0, 5.0, -2.0),
        Vector3::new(1.0, 0.0, 0.0),
        2.0,
        4.0,
    );
    let bore = PI * 4.0 * 4.0;
    for (label, tool, operation, expected) in [
        ("internal union", &inside, Union, 1000.0),
        ("internal removal", &inside, Removal, 1000.0 - bore),
        ("external union", &outside, Union, 1000.0 + bore),
        ("external removal", &outside, Removal, 1000.0),
    ] {
        let result = cadio_kernel::fuse::general_fuse(&stock, tool, operation, tol)
            .unwrap_or_else(|error| panic!("{label}: {error}"));
        validate(&result.body).unwrap_or_else(|error| panic!("{label}: {error:?}"));
        assert!(
            is_closed(&tessellate(&result.body, tol).unwrap()),
            "{label}: tangent result mesh must close"
        );
        let volume = mass::volume(&result.body);
        assert!(
            (volume - expected).abs() <= 1e-5,
            "{label}: volume {volume} != {expected}"
        );
    }
}

#[test]
fn tangent_cylinders_produce_valid_closed_bodies_with_exact_volume() {
    use BooleanOperation::{Removal, Union};
    use std::f64::consts::PI;
    let tol = Tolerance::default();
    let small = cyl_axis(
        Point3::new(0.0, 0.0, 5.0),
        Vector3::new(0.0, 0.0, 1.0),
        2.0,
        10.0,
    );
    let external = cyl_axis(
        Point3::new(5.0, 0.0, 5.0),
        Vector3::new(0.0, 0.0, 1.0),
        3.0,
        10.0,
    );
    let large = cyl_axis(
        Point3::new(0.0, 0.0, 5.0),
        Vector3::new(0.0, 0.0, 1.0),
        5.0,
        10.0,
    );
    let internal = cyl_axis(
        Point3::new(3.0, 0.0, 5.0),
        Vector3::new(0.0, 0.0, 1.0),
        2.0,
        10.0,
    );
    let small_volume = PI * 4.0 * 10.0;
    let external_volume = PI * 9.0 * 10.0;
    let large_volume = PI * 25.0 * 10.0;
    let internal_volume = PI * 4.0 * 10.0;
    for (label, left, right, operation, expected) in [
        (
            "external union",
            &small,
            &external,
            Union,
            small_volume + external_volume,
        ),
        ("external removal", &small, &external, Removal, small_volume),
        ("internal union", &large, &internal, Union, large_volume),
        (
            "internal removal",
            &large,
            &internal,
            Removal,
            large_volume - internal_volume,
        ),
    ] {
        let result = cadio_kernel::fuse::general_fuse(left, right, operation, tol)
            .unwrap_or_else(|error| panic!("{label}: {error}"));
        validate(&result.body).unwrap_or_else(|error| panic!("{label}: {error:?}"));
        let volume = mass::volume(&result.body);
        assert!(
            (volume - expected).abs() <= 1e-5,
            "{label}: volume {volume} != {expected}"
        );
    }
}

#[test]
fn periodic_seam_crossing_boolean_has_matching_arcs_and_exact_volume() {
    use BooleanOperation::{Intersection, Removal, Union};
    use std::f64::consts::PI;
    let tol = Tolerance::default();
    let cylinder = cyl_axis(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        3.0,
        10.0,
    );
    let notch = box_body(-5.0, 2.0, -2.0, 10.0, 3.0, 4.0);
    let segment = 9.0 * (2.0_f64 / 3.0).acos() - 2.0 * 5.0_f64.sqrt();
    let notch_volume = 4.0 * segment;
    let cylinder_volume = 90.0 * PI;
    for (label, operation, expected) in [
        ("notch removal", Removal, cylinder_volume - notch_volume),
        ("notch union", Union, cylinder_volume + 120.0 - notch_volume),
    ] {
        let result = cadio_kernel::fuse::general_fuse(&cylinder, &notch, operation, tol)
            .unwrap_or_else(|error| panic!("{label}: {error}"));
        validate(&result.body).unwrap_or_else(|error| panic!("{label}: {error:?}"));
        assert!(
            is_closed(&tessellate(&result.body, tol).unwrap()),
            "{label}: seam-crossing mesh must close"
        );
        let volume = mass::volume(&result.body);
        assert!(
            (volume - expected).abs() <= 1e-4,
            "{label}: volume {volume} != {expected}"
        );
    }

    // The same crossing on a cylinder whose lateral surface is split into two seam patches.
    let patched = seam_patched_cylinder(3.0, 5.0);
    validate(&patched).expect("the seam-patched cylinder itself is valid");
    for (label, operation, expected) in [
        (
            "patched notch removal",
            Removal,
            cylinder_volume - notch_volume,
        ),
        (
            "patched notch union",
            Union,
            cylinder_volume + 120.0 - notch_volume,
        ),
    ] {
        let result = cadio_kernel::fuse::general_fuse(&patched, &notch, operation, tol)
            .unwrap_or_else(|error| panic!("{label}: {error}"));
        validate(&result.body).unwrap_or_else(|error| panic!("{label}: {error:?}"));
        assert!(
            is_closed(&tessellate(&result.body, tol).unwrap()),
            "{label}: patched seam-crossing mesh must close"
        );
        let volume = mass::volume(&result.body);
        assert!(
            (volume - expected).abs() <= 1e-4,
            "{label}: volume {volume} != {expected}"
        );
    }

    // Two equal perpendicular cylinders meet along ellipses that cross the seam at tangency
    // points. Splitting one cylinder into seam patches clamps those branches on both faces, so
    // their endpoints must weld exactly across the seam rather than leave a gap.
    let crossing = cyl_axis(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        3.0,
        10.0,
    );
    let steinmetz = 16.0 * 27.0 / 3.0;
    for (label, operation, expected) in [
        ("patched Steinmetz intersection", Intersection, steinmetz),
        (
            "patched Steinmetz removal",
            Removal,
            cylinder_volume - steinmetz,
        ),
        (
            "patched Steinmetz union",
            Union,
            2.0 * cylinder_volume - steinmetz,
        ),
    ] {
        let result = cadio_kernel::fuse::general_fuse(&patched, &crossing, operation, tol)
            .unwrap_or_else(|error| panic!("{label}: {error}"));
        validate(&result.body).unwrap_or_else(|error| panic!("{label}: {error:?}"));
        assert!(
            is_closed(&tessellate(&result.body, tol).unwrap()),
            "{label}: patched crossing mesh must close"
        );
        let volume = mass::volume(&result.body);
        assert!(
            (volume - expected).abs() <= 1e-4,
            "{label}: volume {volume} != {expected}"
        );
    }
}

#[test]
fn a_shallow_valley_has_one_contact_line_or_two_resolved_crossings() {
    let tol = Tolerance::default();
    let valley = quadratic_nurbs_patch(0.001, 0.);
    let section = |height| {
        let plane = SurfaceDef::Plane {
            origin: Point3::new(0., 0., height),
            normal: Vector3::new(0., 0., 1.),
        };
        intersect_surfaces(
            &valley,
            Domain::new(0., 1., 0., 1.),
            &plane,
            Domain::new(-1., 1., -1., 1.),
            tol,
        )
        .unwrap()
    };
    assert!(matches!(section(0.), SsiOutcome::TangentLine { .. }));
    // z = 0.001 x² meets z = 0.00004 at x = ±0.2, at just 0.0004 rad.
    let SsiOutcome::Transverse { branches } = section(0.00004) else {
        panic!("a plane clear of the valley floor must cut both slopes")
    };
    assert_eq!(branches.len(), 2);
    for x in [-0.2, 0.2] {
        assert!(branches.iter().any(|branch| {
            !branch.closed
                && branch.max_error <= tol.linear()
                && [0., 0.5, 1.]
                    .iter()
                    .all(|&t| (branch.curve_3d.point_at(t).x - x).abs() < 1e-5)
        }));
    }
}

#[test]
fn tangent_segments_end_at_the_shorter_plates_rims_in_either_order() {
    use cadio_kernel::fillet::{fillet_vertical_edges, vertical_edges};
    use std::f64::consts::PI;

    let tol = Tolerance::default();
    let block = box_body(-12., 3., -7., 47., 31., 18.);
    let plate = box_body(-12., 3., 2., 47., 31., 2.5);
    let plate = fillet_vertical_edges(&plate, &vertical_edges(&plate), 3.).unwrap();
    let expected = (47. * 31. - (4. - PI) * 9.) * 2.5;
    for (a, b) in [(&block, &plate), (&plate, &block)] {
        let common = cadio_kernel::fuse::general_fuse(a, b, BooleanOperation::Intersection, tol)
            .expect("the rounded plate shares four wall planes with the block")
            .body;
        validate(&common).unwrap();
        assert!((mass::try_volume(&common).unwrap() - expected).abs() < 1e-8);
    }
}

#[test]
fn seam_aligned_tangent_cylinders_close_with_exact_volume_in_either_order() {
    use BooleanOperation::{Intersection, Removal, Union};
    use std::f64::consts::PI;

    let tol = Tolerance::default();
    // Build cylinders on Plane::xy() (u = 0 at +X) so the periodic seam of the left cylinder
    // lies directly on the tangent contact line x = +R, y = 0.
    let cyl_xy = |x: f64, z: f64, radius: f64, height: f64| {
        extrude_on(
            &Profile::circle(radius),
            Plane::new(
                Point3::new(x, 0.0, z),
                Vector3::new(0.0, 0.0, 1.0),
                Vector3::new(1.0, 0.0, 0.0),
            ),
            Limit::offset(height * 0.5),
            Limit::offset(height * 0.5),
            tol,
        )
        .unwrap()
    };

    // Helper: verify every directed mesh half-edge is balanced (zero open boundary cracks), even
    // when two tangent shells or walls meet along a shared 1D line in R^3.
    type VertexKey = (i64, i64, i64);
    let assert_balanced_half_edges = |label: &str, body: &Body| {
        let tris = tessellate(body, tol).unwrap_or_else(|e| panic!("{label} tessellate: {e}"));
        assert!(!tris.is_empty(), "{label} mesh must be non-empty");
        let key = |p: Point3| -> VertexKey {
            (
                (p.x * 1e9).round() as i64,
                (p.y * 1e9).round() as i64,
                (p.z * 1e9).round() as i64,
            )
        };
        let mut directed: std::collections::BTreeMap<(VertexKey, VertexKey), usize> =
            std::collections::BTreeMap::new();
        for t in &tris {
            for (a, b) in [(t.a, t.b), (t.b, t.c), (t.c, t.a)] {
                *directed.entry((key(a), key(b))).or_default() += 1;
            }
        }
        assert!(
            directed
                .iter()
                .all(|(&(a, b), &count)| directed.get(&(b, a)).copied() == Some(count)),
            "{label} mesh has unbalanced/open boundary half-edges"
        );
    };

    // Helper: verify each shell in a multi-shell body is individually a watertight closed mesh.
    let assert_each_shell_closed = |label: &str, body: &Body| {
        for (idx, shell) in body.shells.iter().enumerate() {
            let mut single = body.clone();
            single.shells = vec![shell.clone()];
            let tris = tessellate(&single, tol)
                .unwrap_or_else(|e| panic!("{label} shell {idx} tessellate: {e}"));
            assert!(
                is_closed(&tris),
                "{label} shell {idx} must tessellate watertightly"
            );
        }
    };

    // 1. Externally tangent R=10, H=40 cylinders at x=0 and x=20 (seam of c1 lies on x=10).
    let c1 = cyl_xy(0.0, 0.0, 10.0, 40.0);
    let c2 = cyl_xy(20.0, 0.0, 10.0, 40.0);
    let cyl_vol = PI * 100.0 * 40.0;
    for (label, left, right) in [("c1+c2", &c1, &c2), ("c2+c1", &c2, &c1)] {
        let joined = cadio_kernel::fuse::general_fuse(left, right, Union, tol)
            .unwrap_or_else(|err| panic!("{label} union failed: {err}"));
        validate(&joined.body).unwrap_or_else(|err| panic!("{label} union invalid: {err:?}"));
        assert_eq!(joined.body.shells.len(), 2, "{label} union shell count");
        assert_each_shell_closed(&format!("{label} union"), &joined.body);
        let vol = mass::volume(&joined.body);
        assert!(
            (vol - 2.0 * cyl_vol).abs() <= 1e-5,
            "{label} union volume {vol} != {}",
            2.0 * cyl_vol
        );

        let diff = cadio_kernel::fuse::general_fuse(left, right, Removal, tol)
            .unwrap_or_else(|err| panic!("{label} removal failed: {err}"));
        validate(&diff.body).unwrap_or_else(|err| panic!("{label} removal invalid: {err:?}"));
        assert!(
            is_closed(&tessellate(&diff.body, tol).unwrap()),
            "{label} removal mesh must close"
        );
        assert!(
            (mass::volume(&diff.body) - cyl_vol).abs() <= 1e-5,
            "{label} removal volume mismatch"
        );

        let inter = cadio_kernel::fuse::general_fuse(left, right, Intersection, tol);
        assert!(
            matches!(
                inter,
                Err(cadio_kernel::KernelError::Unsupported {
                    capability: cadio_kernel::capability::Capability::Boolean(Intersection),
                    ..
                })
            ),
            "{label} grazing intersection must refuse empty volume, got {inter:?}"
        );
    }

    // 2. Z-shifted externally tangent cylinders (tangent segment is a strict sub-interval of seams).
    let c2_shifted = cyl_xy(20.0, 20.0, 10.0, 40.0);
    let shifted_union = cadio_kernel::fuse::general_fuse(&c1, &c2_shifted, Union, tol)
        .expect("z-shifted seam-aligned tangent union");
    validate(&shifted_union.body).expect("z-shifted union validates");
    assert_eq!(shifted_union.body.shells.len(), 2);
    assert_each_shell_closed("z-shifted union", &shifted_union.body);
    assert!((mass::volume(&shifted_union.body) - 2.0 * cyl_vol).abs() <= 1e-5);

    // 3. Internally tangent R=10 @ x=0 and R=5 @ x=5 (BOTH periodic seams coincide on x=10, y=0).
    let inner = cyl_xy(5.0, 0.0, 5.0, 40.0);
    let inner_vol = PI * 25.0 * 40.0;
    for (label, op, expected) in [
        ("internal union", Union, cyl_vol),
        ("internal intersection", Intersection, inner_vol),
        ("internal removal", Removal, cyl_vol - inner_vol),
    ] {
        let res = cadio_kernel::fuse::general_fuse(&c1, &inner, op, tol)
            .unwrap_or_else(|err| panic!("{label} failed: {err}"));
        validate(&res.body).unwrap_or_else(|err| panic!("{label} invalid: {err:?}"));
        assert_balanced_half_edges(label, &res.body);
        let vol = mass::volume(&res.body);
        assert!(
            (vol - expected).abs() <= 1e-5,
            "{label}: volume {vol} != {expected}"
        );
    }
}
