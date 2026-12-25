//! Regression tests for chained Booleans on periodic curved surfaces:
//! 1. Double-ended curved-tube cope (solid bar, extruded hollow tube, and boolean-bored tube;
//!    parallel posts, orthogonal posts, and short overlapping-axial-bbox double cope).
//! 2. Hollow tube with 1 and 2 perpendicular cross-holes (both boolean-bored single-face bore
//!    and extruded 4-arc bore, parallel and orthogonal cross-hole axes).
//! 3. Solid cylinder with 2 and 3 sequential perpendicular cross-holes.
//! 4. Mixed chained periodic cuts (cross-drilled then coped, coped then cross-drilled,
//!    and rim-breaking / hole-intersecting fallback cuts exercising `face_split::open_band`).

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "integration tests")]

use std::f64::consts::PI;

use cadio_kernel::capability::BooleanOperation;
use cadio_kernel::fuse::general_fuse;
use cadio_kernel::mass::volume;
use cadio_kernel::solid_boolean::combine_bodies;
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_kernel::validate::validate;
use cadio_kernel::weldment::cope_member_to_body;
use cadio_kernel::{Limit, extrude_on};
use cadio_model::{Body, Plane, Point2, Point3, Profile, Segment, Tolerance, Vector3};

fn cyl_z(cx: f64, cy: f64, z0: f64, z1: f64, r: f64) -> Body {
    let mid = 0.5 * (z0 + z1);
    let half = 0.5 * (z1 - z0);
    let plane = Plane::new(
        Point3::new(cx, cy, mid),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        &Profile::circle(r),
        plane,
        Limit::offset(half),
        Limit::offset(half),
        Tolerance::default(),
    )
    .expect("cyl_z")
}

fn cyl_x(x0: f64, x1: f64, cy: f64, cz: f64, r: f64) -> Body {
    let mid = 0.5 * (x0 + x1);
    let half = 0.5 * (x1 - x0);
    let plane = Plane::new(
        Point3::new(mid, cy, cz),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
    );
    extrude_on(
        &Profile::circle(r),
        plane,
        Limit::offset(half),
        Limit::offset(half),
        Tolerance::default(),
    )
    .expect("cyl_x")
}

fn cyl_y(cx: f64, y0: f64, y1: f64, cz: f64, r: f64) -> Body {
    let mid = 0.5 * (y0 + y1);
    let half = 0.5 * (y1 - y0);
    let plane = Plane::new(
        Point3::new(cx, mid, cz),
        Vector3::new(0.0, 1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        &Profile::circle(r),
        plane,
        Limit::offset(half),
        Limit::offset(half),
        Tolerance::default(),
    )
    .expect("cyl_y")
}

fn box_body(x0: f64, y0: f64, z0: f64, dx: f64, dy: f64, dz: f64) -> Body {
    let plane = Plane::new(
        Point3::new(x0 + dx * 0.5, y0 + dy * 0.5, z0 + dz * 0.5),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        &Profile::rectangle(dx, dy),
        plane,
        Limit::offset(dz * 0.5),
        Limit::offset(dz * 0.5),
        Tolerance::default(),
    )
    .expect("box")
}

fn hollow_round_tube(
    od: f64,
    wall: f64,
    plane: Plane,
    below: f64,
    above: f64,
    tol: Tolerance,
) -> Body {
    let ro = 0.5 * od;
    let ri = ro - wall;
    let outer = Profile::circle(ro);
    let inner_pts = [
        Point2::new(ri, 0.0),
        Point2::new(0.0, -ri),
        Point2::new(-ri, 0.0),
        Point2::new(0.0, ri),
    ];
    let d = ri * std::f64::consts::FRAC_1_SQRT_2;
    let inner_mids = [
        Point2::new(d, -d),
        Point2::new(-d, -d),
        Point2::new(-d, d),
        Point2::new(d, d),
    ];
    let hole: Vec<Segment> = (0..4)
        .map(|i| {
            Segment::arc_through(inner_pts[i], inner_mids[i], inner_pts[(i + 1) % 4])
                .expect("valid inner arc")
        })
        .collect();
    let profile = outer.with_holes(vec![hole]);
    extrude_on(
        &profile,
        plane,
        Limit::offset(below),
        Limit::offset(above),
        tol,
    )
    .expect("hollow round tube")
}

/// Exact volume of the intersection of two orthogonal cylinders of radii `r_big >= r_small`
/// whose axes intersect.
fn orthogonal_cylinder_intersection_volume(r_big: f64, r_small: f64) -> f64 {
    let n = 4000;
    let dy = (2.0 * r_small) / (n as f64);
    (0..n)
        .map(|i| {
            let y = -r_small + (i as f64 + 0.5) * dy;
            4.0 * (r_small * r_small - y * y).sqrt() * (r_big * r_big - y * y).sqrt() * dy
        })
        .sum()
}

fn assert_valid_closed_and_volume(label: &str, body: &Body, expected_vol: f64, rel_tol: f64) {
    let v = validate(body);
    assert!(v.is_ok(), "{label}: validate failed: {v:?}");
    let mesh = tessellate(body, Tolerance::default()).expect("tessellate");
    assert!(is_closed(&mesh), "{label}: mesh is not closed");
    let mv = mesh_volume(&mesh);
    let av = volume(body);
    assert!(
        (mv - expected_vol).abs() / expected_vol < rel_tol,
        "{label}: mesh_volume {mv:.4} vs expected {expected_vol:.4} (analytic {av:.4})"
    );
    assert!(
        (av - expected_vol).abs() / expected_vol < rel_tol,
        "{label}: analytic volume {av:.4} vs expected {expected_vol:.4} (mesh {mv:.4})"
    );
}

#[test]
fn double_ended_curved_tube_cope_solid_and_hollow() {
    let tol = Tolerance::default();
    let post_l = hollow_round_tube(
        30.0,
        3.0,
        Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        60.0,
        60.0,
        tol,
    );
    let post_r = hollow_round_tube(
        30.0,
        3.0,
        Plane::new(
            Point3::new(200.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        60.0,
        60.0,
        tol,
    );
    let post_r_ortho = hollow_round_tube(
        30.0,
        3.0,
        Plane::new(
            Point3::new(200.0, 0.0, 0.0),
            Vector3::new(0.0, 1.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
        ),
        60.0,
        60.0,
        tol,
    );

    // 1a. Solid round bar OD=20 (R=10) from x=0..200 coped at both ends against parallel R=15 posts.
    let solid_bar = cyl_x(0.0, 200.0, 0.0, 0.0, 10.0);
    let solid_one = cope_member_to_body(&solid_bar, &post_l, Point3::new(100.0, 0.0, 0.0), tol)
        .expect("solid bar cope #1");
    let solid_two = cope_member_to_body(&solid_one, &post_r, Point3::new(100.0, 0.0, 0.0), tol)
        .expect("solid bar cope #2 (parallel)");
    let v_cut_outer = 0.5 * orthogonal_cylinder_intersection_volume(15.0, 10.0);
    let exp_solid = PI * 10.0 * 10.0 * 200.0 - 2.0 * v_cut_outer;
    assert_valid_closed_and_volume("solid_double_cope_parallel", &solid_two, exp_solid, 5e-3);

    // 1b. Solid round bar coped against orthogonal posts.
    let solid_ortho =
        cope_member_to_body(&solid_one, &post_r_ortho, Point3::new(100.0, 0.0, 0.0), tol)
            .expect("solid bar cope #2 (orthogonal)");
    assert_valid_closed_and_volume("solid_double_cope_ortho", &solid_ortho, exp_solid, 5e-3);

    // 1c. Extruded hollow round tube OD=20, t=2 (R_out=10, R_in=8) coped at both ends.
    let plane_x = Plane::new(
        Point3::new(100.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
    );
    let hollow_bar = hollow_round_tube(20.0, 2.0, plane_x, 100.0, 100.0, tol);
    let hollow_one = cope_member_to_body(&hollow_bar, &post_l, Point3::new(100.0, 9.0, 0.0), tol)
        .expect("hollow tube cope #1");
    let hollow_two = cope_member_to_body(&hollow_one, &post_r, Point3::new(100.0, 9.0, 0.0), tol)
        .expect("hollow tube cope #2 (parallel)");
    let v_cut_inner = 0.5 * orthogonal_cylinder_intersection_volume(15.0, 8.0);
    let exp_hollow = PI * (10.0 * 10.0 - 8.0 * 8.0) * 200.0 - 2.0 * (v_cut_outer - v_cut_inner);
    assert_valid_closed_and_volume("hollow_double_cope_parallel", &hollow_two, exp_hollow, 5e-3);

    let hollow_ortho = cope_member_to_body(
        &hollow_one,
        &post_r_ortho,
        Point3::new(100.0, 9.0, 0.0),
        tol,
    )
    .expect("hollow tube cope #2 (orthogonal)");
    assert_valid_closed_and_volume("hollow_double_cope_ortho", &hollow_ortho, exp_hollow, 5e-3);

    // 1d. Boolean-bored hollow tube (single periodic Reversed inner bore face) coped at both ends.
    let outer_x = cyl_x(0.0, 200.0, 0.0, 0.0, 10.0);
    let inner_x = cyl_x(-10.0, 210.0, 0.0, 0.0, 8.0);
    let bool_hollow = combine_bodies(&outer_x, &inner_x, BooleanOperation::Removal, tol)
        .expect("boolean hollow tube along X");
    let bh_one = cope_member_to_body(&bool_hollow, &post_l, Point3::new(100.0, 9.0, 0.0), tol)
        .expect("boolean hollow cope #1");
    let bh_two = cope_member_to_body(&bh_one, &post_r, Point3::new(100.0, 9.0, 0.0), tol)
        .expect("boolean hollow cope #2");
    assert_valid_closed_and_volume("bool_hollow_double_cope", &bh_two, exp_hollow, 5e-3);
}

#[test]
fn short_double_coped_tube_with_overlapping_saddle_axial_extents() {
    let tol = Tolerance::default();
    // Hollow tube OD=20, t=2 (R_out=10, R_in=8) coped against orthogonal R=15 posts spaced 28mm:
    // - left post (along Z at x=0): outer saddle x(θ) in [11.18, 15.0], inner in [12.69, 15.0]
    // - right post (along Y at x=28): outer saddle x(θ) in [13.0, 16.82], inner in [13.0, 15.31]
    // Scalar axial bounding boxes OVERLAP by 2.0mm ([11.18, 15.0] vs [13.0, 16.82]),
    // yet everywhere on the tube wall (8 <= r <= 10) x_right(r, θ) - x_left(r, θ) >= 0.21mm > 0!
    // (For a solid bar at D=28 the two R=15 posts would intersect each other at y=z=0.)
    let post_l = cyl_z(0.0, 0.0, -40.0, 40.0, 15.0);
    let post_r = cyl_y(28.0, -40.0, 40.0, 0.0, 15.0);
    let plane_x = Plane::new(
        Point3::new(14.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
    );
    let tube = hollow_round_tube(20.0, 2.0, plane_x, 14.0, 14.0, tol);

    // Anchor (14, 6.5, 6.5): r = 9.19 in (8, 10) (inside tube wall), dist² to post_l = 238.25 > 225,
    // dist² to post_r = 238.25 > 225 (outside both posts).
    let anchor = Point3::new(14.0, 6.5, 6.5);
    let after_1 =
        cope_member_to_body(&tube, &post_l, anchor, tol).expect("short hollow tube cope #1");
    let after_2 = cope_member_to_body(&after_1, &post_r, anchor, tol)
        .expect("short hollow tube cope #2 with overlapping scalar v-extents");
    let v_cut_out = 0.5 * orthogonal_cylinder_intersection_volume(15.0, 10.0);
    let v_cut_in = 0.5 * orthogonal_cylinder_intersection_volume(15.0, 8.0);
    let exp_vol = PI * (10.0 * 10.0 - 8.0 * 8.0) * 28.0 - 2.0 * (v_cut_out - v_cut_in);
    assert_valid_closed_and_volume("short_double_coped_tube", &after_2, exp_vol, 5e-3);
}

#[test]
fn hollow_tube_with_one_and_two_perpendicular_cross_holes() {
    let tol = Tolerance::default();
    let r_out = 20.0;
    let r_in = 16.0;
    let h = 120.0;
    let r_hole = 6.0;
    let v_tube = PI * (r_out * r_out - r_in * r_in) * h;
    let v_one_hole = orthogonal_cylinder_intersection_volume(r_out, r_hole)
        - orthogonal_cylinder_intersection_volume(r_in, r_hole);

    // 2a. Hollow tube created by boolean subtraction (single periodic inner bore + 2-arc outer rims).
    let outer = cyl_z(0.0, 0.0, -60.0, 60.0, r_out);
    let bore = cyl_z(0.0, 0.0, -70.0, 70.0, r_in);
    let bool_tube =
        combine_bodies(&outer, &bore, BooleanOperation::Removal, tol).expect("boolean hollow tube");

    let hole1 = cyl_x(-30.0, 30.0, 0.0, 20.0, r_hole);
    let hole2 = cyl_x(-30.0, 30.0, 0.0, -20.0, r_hole);
    let hole2_y = cyl_y(0.0, -30.0, 30.0, -20.0, r_hole);

    let bool_after_1 = general_fuse(&bool_tube, &hole1, BooleanOperation::Removal, tol)
        .expect("boolean hollow tube cross-hole #1")
        .body;
    assert_valid_closed_and_volume(
        "bool_hollow_1_hole",
        &bool_after_1,
        v_tube - v_one_hole,
        5e-3,
    );

    let bool_after_2 = general_fuse(&bool_after_1, &hole2, BooleanOperation::Removal, tol)
        .expect("boolean hollow tube cross-hole #2 (parallel)")
        .body;
    assert_valid_closed_and_volume(
        "bool_hollow_2_holes_parallel",
        &bool_after_2,
        v_tube - 2.0 * v_one_hole,
        5e-3,
    );

    let bool_after_2_y = general_fuse(&bool_after_1, &hole2_y, BooleanOperation::Removal, tol)
        .expect("boolean hollow tube cross-hole #2 (orthogonal)")
        .body;
    assert_valid_closed_and_volume(
        "bool_hollow_2_holes_ortho",
        &bool_after_2_y,
        v_tube - 2.0 * v_one_hole,
        5e-3,
    );

    // 2b. Hollow tube created by direct extrusion (4-arc inner bore).
    let ext_tube = hollow_round_tube(40.0, 4.0, Plane::xy(), 60.0, 60.0, tol);
    let ext_after_1 = general_fuse(&ext_tube, &hole1, BooleanOperation::Removal, tol)
        .expect("extruded hollow tube cross-hole #1")
        .body;
    assert_valid_closed_and_volume("ext_hollow_1_hole", &ext_after_1, v_tube - v_one_hole, 5e-3);

    let ext_after_2 = general_fuse(&ext_after_1, &hole2, BooleanOperation::Removal, tol)
        .expect("extruded hollow tube cross-hole #2")
        .body;
    assert_valid_closed_and_volume(
        "ext_hollow_2_holes",
        &ext_after_2,
        v_tube - 2.0 * v_one_hole,
        5e-3,
    );
}

#[test]
fn solid_cylinder_with_sequential_perpendicular_cross_holes() {
    let tol = Tolerance::default();
    let r_out = 20.0;
    let h = 120.0;
    let r_hole = 6.0;
    let v_cyl = PI * r_out * r_out * h;
    let v_one_hole = orthogonal_cylinder_intersection_volume(r_out, r_hole);

    let cyl = cyl_z(0.0, 0.0, -60.0, 60.0, r_out);
    let hole1 = cyl_x(-30.0, 30.0, 0.0, 20.0, r_hole);
    let hole2 = cyl_x(-30.0, 30.0, 0.0, -20.0, r_hole);
    let hole2_y = cyl_y(0.0, -30.0, 30.0, -20.0, r_hole);
    let hole3_y = cyl_y(0.0, -30.0, 30.0, 0.0, r_hole);

    let after_1 = general_fuse(&cyl, &hole1, BooleanOperation::Removal, tol)
        .expect("solid cyl cross-hole #1")
        .body;
    assert_valid_closed_and_volume("solid_1_hole", &after_1, v_cyl - v_one_hole, 5e-3);

    let after_2 = general_fuse(&after_1, &hole2, BooleanOperation::Removal, tol)
        .expect("solid cyl cross-hole #2 (parallel)")
        .body;
    assert_valid_closed_and_volume(
        "solid_2_holes_parallel",
        &after_2,
        v_cyl - 2.0 * v_one_hole,
        5e-3,
    );

    let after_2_y = general_fuse(&after_1, &hole2_y, BooleanOperation::Removal, tol)
        .expect("solid cyl cross-hole #2 (orthogonal)")
        .body;
    assert_valid_closed_and_volume(
        "solid_2_holes_ortho",
        &after_2_y,
        v_cyl - 2.0 * v_one_hole,
        5e-3,
    );

    let after_3 = general_fuse(&after_2, &hole3_y, BooleanOperation::Removal, tol)
        .expect("solid cyl cross-hole #3")
        .body;
    assert_valid_closed_and_volume("solid_3_holes", &after_3, v_cyl - 3.0 * v_one_hole, 5e-3);
}

#[test]
fn chained_periodic_mixed_cope_drill_and_rim_notch_fallback() {
    let tol = Tolerance::default();
    let v_cut_cope = 0.5 * orthogonal_cylinder_intersection_volume(15.0, 10.0);
    let v_cut_hole = orthogonal_cylinder_intersection_volume(10.0, 4.0);

    // 4a. Cross-drilled bar THEN saddle-coped at one end (routes existing internal holes to sub-band).
    let bar = cyl_x(0.0, 160.0, 0.0, 0.0, 10.0);
    let hole = cyl_z(80.0, 0.0, -20.0, 20.0, 4.0);
    let post = cyl_z(0.0, 0.0, -40.0, 40.0, 15.0);

    let drilled = general_fuse(&bar, &hole, BooleanOperation::Removal, tol)
        .expect("cross-drill bar")
        .body;
    let drilled_then_coped =
        cope_member_to_body(&drilled, &post, Point3::new(130.0, 0.0, 0.0), tol)
            .expect("cope already cross-drilled bar");
    let exp_mixed = PI * 100.0 * 160.0 - v_cut_hole - v_cut_cope;
    assert_valid_closed_and_volume("drilled_then_coped", &drilled_then_coped, exp_mixed, 5e-3);

    // 4b. Perforated cylinder THEN notched through its top rim by a box (exercises `open_band`
    // fallback in `face_split` on a periodic face that already carries `internal` hole loops!).
    let cyl = cyl_z(0.0, 0.0, -60.0, 60.0, 20.0);
    let cross_hole = cyl_x(-30.0, 30.0, 0.0, -20.0, 6.0);
    let perforated = general_fuse(&cyl, &cross_hole, BooleanOperation::Removal, tol)
        .expect("perforate cyl")
        .body;
    let notch = box_body(10.0, -5.0, 40.0, 15.0, 10.0, 30.0);
    let notched = general_fuse(&perforated, &notch, BooleanOperation::Removal, tol)
        .expect("notch top rim of already-perforated cylinder")
        .body;
    assert!(
        validate(&notched).is_ok(),
        "notched perforated cylinder must validate: {:?}",
        validate(&notched)
    );
    let mesh = tessellate(&notched, tol).expect("tessellate notched perforated cyl");
    assert!(
        is_closed(&mesh),
        "notched perforated cyl mesh must be closed"
    );
    assert!(
        volume(&notched) < volume(&perforated) - 100.0,
        "rim notch must remove material from perforated cylinder"
    );
}
