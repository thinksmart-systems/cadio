//! Local offset-face self-intersection trimming & recovery for 3D `shell()` and `offset_solid()`.
//!
//! Verifies that thin steps, narrow ribs, concave corners, ribbed pockets, and planar-cylindrical
//! stepped brackets trim local offset self-intersections cleanly to exact analytical volumes and
//! watertight meshes, while honestly refusing curvature collapse and macroscopic wall-through-wall
//! collapse.

#![allow(clippy::expect_used, reason = "integration test assertions")]

use std::f64::consts::PI;

use cadio_kernel::blend::fillet_edges;
use cadio_kernel::capability::{BooleanOperation, Limit};
use cadio_kernel::extrude::{extrude, extrude_on};
use cadio_kernel::shell::{offset_solid, shell, shell_faces};
use cadio_kernel::solid_boolean::combine_bodies;
use cadio_kernel::validate::validate;
use cadio_kernel::{is_closed, mass, tessellate};
use cadio_model::commands::ShellParams;
use cadio_model::{
    Body, EntityId, Plane, Point2, Point3, Profile, Segment, Sense, SurfaceDef, Tolerance, Turn,
    Vector3,
};

fn box_from_bounds(x0: f64, x1: f64, y0: f64, y1: f64, z0: f64, z1: f64) -> Body {
    let plane = Plane::new(
        Point3::new(0.5 * (x0 + x1), 0.5 * (y0 + y1), 0.5 * (z0 + z1)),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        &Profile::rectangle(x1 - x0, y1 - y0),
        plane,
        Limit::offset(0.5 * (z1 - z0)),
        Limit::offset(0.5 * (z1 - z0)),
        Tolerance::default(),
    )
    .expect("box")
}

fn find_plane_face_at(body: &Body, normal: Vector3, point: Point3) -> EntityId {
    let target = normal.normalized().expect("unit normal");
    for shell in &body.shells {
        for face in &shell.faces {
            if let Some(SurfaceDef::Plane { origin, normal: n }) = body.surface(face.surface) {
                let n = n.normalized().expect("unit plane normal");
                let outward = if face.sense == Sense::Forward {
                    n
                } else {
                    n * -1.0
                };
                if outward.dot(target) > 0.99 && (point - *origin).dot(outward).abs() < 1e-3 {
                    return face.id;
                }
            }
        }
    }
    panic!("no plane face matching normal {normal:?} at {point:?}");
}

fn assert_watertight_and_volume(body: &Body, expected_vol: f64, tol: f64, label: &str) {
    assert_eq!(validate(body), Ok(()), "{label}: validate failed");
    let vol = mass::volume(body);
    assert!(
        (vol - expected_vol).abs() <= tol,
        "{label}: expected volume {expected_vol:.6}, got {vol:.6} (diff {:.6})",
        (vol - expected_vol).abs()
    );
    let mesh = tessellate(body, Tolerance::default()).expect("tessellate");
    assert!(is_closed(&mesh), "{label}: mesh is not watertight");
}

#[test]
fn shell_stepped_bracket_with_thin_step_absorbs_sliver_and_matches_analytical_volume() {
    // Stepped bracket: base [0, 40] x [0, 20] x [0, 20] union thin upper step [0, 15] x [0, 20] x [20, 22].
    // The upper step height is 2 mm < wall = 3 mm, so the upper step's offset roof lies at z = 19
    // (inside the base's cavity z in [3, 17] / below z = 20): the thin 2 mm step stays solid while
    // the base hollows cleanly under z = 17!
    let base = box_from_bounds(0.0, 40.0, 0.0, 20.0, 0.0, 20.0);
    let step = box_from_bounds(0.0, 15.0, 0.0, 20.0, 20.0, 22.0);
    let bracket = combine_bodies(&base, &step, BooleanOperation::Union, Tolerance::default())
        .expect("union stepped bracket");
    let orig_vol = 40.0 * 20.0 * 20.0 + 15.0 * 20.0 * 2.0; // 16_600
    assert!((mass::volume(&bracket) - orig_vol).abs() < 1e-4);

    // 1. Open bottom face (z = 0), wall = 3.0 mm:
    // Cavity region is x in [3, 37], y in [3, 17], z in [0, 17] under the low roof (z=20 -> 17)
    // and z in [0, 19] under the step (x in [3, 12], y in [3, 17], z in [17, 19])!
    // Wait: let's compute the exact offset intersection cavity:
    // Every non-open face keeps wall = 3 mm:
    // - x >= 3, x <= 37, y >= 3, y <= 17
    // - For x <= 12: roof is z = 22 -> cavity reaches z = 19!
    // - For x >= 12 (within 3 mm of x = 15 step wall, x in [12, 37]): roof is z = 20 -> cavity reaches z = 17!
    // Total cavity = (34 * 14 * 17) + (9 * 14 * 2) = 8092 + 252 = 8344.
    let bottom = find_plane_face_at(
        &bracket,
        Vector3::new(0.0, 0.0, -1.0),
        Point3::new(20.0, 10.0, 0.0),
    );
    let shelled_open = shell_faces(&bracket, &[bottom], 3.0, Tolerance::default())
        .expect("shell stepped bracket with thin step (open bottom)");
    let expected_open_vol = orig_vol - (34.0 * 14.0 * 17.0 + 9.0 * 14.0 * 2.0);
    assert_watertight_and_volume(
        &shelled_open,
        expected_open_vol,
        1e-2,
        "stepped bracket open bottom",
    );

    // 2. Closed hollow (no open face), wall = 3.0 mm:
    // Cavity z starts at z = 3 instead of z = 0:
    // Cavity = (34 * 14 * 14) + (9 * 14 * 2) = 6664 + 252 = 6916.
    let shelled_closed = shell_faces(&bracket, &[], 3.0, Tolerance::default())
        .expect("shell stepped bracket with thin step (closed)");
    let expected_closed_vol = orig_vol - (34.0 * 14.0 * 14.0 + 9.0 * 14.0 * 2.0);
    assert_watertight_and_volume(
        &shelled_closed,
        expected_closed_vol,
        1e-2,
        "stepped bracket closed",
    );
}

#[test]
fn shell_block_with_narrow_rib_absorbs_rib_cleanly_while_hollowing_base() {
    // Base block [0, 40] x [0, 30] x [0, 16] union narrow central rib [18, 22] x [0, 30] x [16, 24].
    // Rib width = 4 mm < 2 * wall (wall = 3 mm -> 2*wall = 6 mm), so the rib's two opposing side
    // offset planes cross each other locally and the rib is cleanly absorbed solid, while the base
    // hollows cleanly underneath!
    let base = box_from_bounds(0.0, 40.0, 0.0, 30.0, 0.0, 16.0);
    let rib = box_from_bounds(18.0, 22.0, 0.0, 30.0, 16.0, 24.0);
    let ribbed = combine_bodies(&base, &rib, BooleanOperation::Union, Tolerance::default())
        .expect("union narrow rib");
    let orig_vol = 40.0 * 30.0 * 16.0 + 4.0 * 30.0 * 8.0; // 20_160

    // Open bottom face (z = 0), wall = 3.0 mm:
    // Because the rib is only 4 mm wide (x in [18, 22]), its walls at x = 18 and x = 22 are within
    // 3 mm of every point inside the rib, so the cavity stays strictly inside the base:
    // x in [3, 37], y in [3, 27], z in [0, 13].
    // Cavity volume = 34 * 24 * 13 = 10_608.
    let bottom = find_plane_face_at(
        &ribbed,
        Vector3::new(0.0, 0.0, -1.0),
        Point3::new(20.0, 15.0, 0.0),
    );
    let shelled = shell_faces(&ribbed, &[bottom], 3.0, Tolerance::default())
        .expect("shell block with narrow rib");
    let expected_vol = orig_vol - (34.0 * 24.0 * 13.0);
    assert_watertight_and_volume(&shelled, expected_vol, 1e-2, "narrow rib absorbed");
}

#[test]
fn shell_ribbed_pocket_2d_extrusion_trims_narrow_protruding_tab() {
    // 2D L/T-shaped ribbed pocket profile extruded in Z:
    // Main body [0, 40] x [0, 30] with a narrow protruding rib [18, 22] x [30, 38] (width 4 mm)
    // and wall = 3.0 mm (> half of 4 mm rib width!).
    let poly = Profile::polyline(&[
        Point2::new(0.0, 0.0),
        Point2::new(40.0, 0.0),
        Point2::new(40.0, 30.0),
        Point2::new(22.0, 30.0),
        Point2::new(22.0, 38.0),
        Point2::new(18.0, 38.0),
        Point2::new(18.0, 30.0),
        Point2::new(0.0, 30.0),
    ])
    .expect("ribbed profile");
    let body = extrude(
        &poly,
        Limit::offset(8.0),
        Limit::offset(8.0),
        Tolerance::default(),
    )
    .expect("extrude ribbed pocket");
    let orig_vol = (40.0 * 30.0 + 4.0 * 8.0) * 16.0;

    // Open top face, wall = 3.0 mm:
    // The 4 mm tab has zero eroded interior (`4 < 2*3`); the eroded cavity is the inset of the
    // 40x30 main rectangle ([3, 37] x [3, 27]) PLUS the exact Euclidean mouth arch between the
    // two r=3 reflex-corner arcs at (18, 30) and (22, 30), whose area is:
    //   2 * (6 - (sqrt(5) + 4.5 * asin(2/3))) ≈ 0.960315 mm² (depth 13 -> 12.4841 mm³).
    let shelled = shell(
        &body,
        &ShellParams {
            id: String::new(),
            wall: 3.0,
            open: Some("top".to_owned()),
            face_ids: None,
            selector: None,
        },
        Tolerance::default(),
    )
    .expect("shell ribbed 2D prism");
    let mouth_arch_area = 2.0 * (6.0 - (5.0_f64.sqrt() + 4.5 * (2.0_f64 / 3.0).asin()));
    let expected_vol = orig_vol - (34.0 * 24.0 + mouth_arch_area) * 13.0;
    assert_watertight_and_volume(&shelled, expected_vol, 0.25, "ribbed 2D prism open top");
}

#[test]
fn shell_stepped_bracket_with_through_bore_keeps_wall_around_bore() {
    // Stepped bracket with a through bore in the wide deck (x=28, y=10, r=3.0) and a narrow upper
    // step [0, 12] x [0, 20] x [16, 18] (height 2 mm < wall = 2.5 mm).
    let base = box_from_bounds(0.0, 40.0, 0.0, 20.0, 0.0, 16.0);
    let step = box_from_bounds(0.0, 12.0, 0.0, 20.0, 16.0, 18.0);
    let bracket = combine_bodies(&base, &step, BooleanOperation::Union, Tolerance::default())
        .expect("union stepped");
    let bore_plane = Plane::new(
        Point3::new(28.0, 10.0, 8.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let bore_tool = extrude_on(
        &Profile::circle(3.0),
        bore_plane,
        Limit::offset(12.0),
        Limit::offset(12.0),
        Tolerance::default(),
    )
    .expect("bore tool");
    let bored = combine_bodies(
        &bracket,
        &bore_tool,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("cut bore");

    let wall = 2.5;
    let bottom = find_plane_face_at(
        &bored,
        Vector3::new(0.0, 0.0, -1.0),
        Point3::new(10.0, 10.0, 0.0),
    );
    let shelled = shell_faces(&bored, &[bottom], wall, Tolerance::default())
        .expect("shell stepped bored bracket");

    // Analytical volume:
    // Orig = 40*20*16 + 12*20*2 - pi*3^2*16
    // Cavity = base inset ([2.5, 37.5] x [2.5, 17.5] x [0, 13.5])
    //        + step extra ([2.5, 9.5] x [2.5, 17.5] x [13.5, 15.5])
    //        - bore outer sleeve (cylinder at (28, 10), r = 3.0 + 2.5 = 5.5, z in [0, 13.5])
    // Notice (28 +/- 5.5 = [22.5, 33.5] inside [2.5, 37.5], 10 +/- 5.5 = [4.5, 15.5] inside [2.5, 17.5])!
    let orig_vol = 40.0 * 20.0 * 16.0 + 12.0 * 20.0 * 2.0 - PI * 9.0 * 16.0;
    let cavity_vol = 35.0 * 15.0 * 13.5 + 7.0 * 15.0 * 2.0 - PI * 5.5 * 5.5 * 13.5;
    let expected_vol = orig_vol - cavity_vol;
    assert_watertight_and_volume(
        &shelled,
        expected_vol,
        0.5,
        "stepped bored bracket open bottom",
    );
}

#[test]
fn outward_offset_solid_trims_narrow_concave_groove_cleanly() {
    // Block [0, 30] x [0, 20] x [0, 12] with a narrow 3 mm groove cut in top: [13.5, 16.5] x [0, 20] x [8, 12].
    // Outward offset by +2.0 mm (> half of 3 mm groove width) fills the groove cleanly without
    // self-intersection!
    let block = box_from_bounds(0.0, 30.0, 0.0, 20.0, 0.0, 12.0);
    let groove = box_from_bounds(13.5, 16.5, -1.0, 21.0, 8.0, 14.0);
    let grooved = combine_bodies(
        &block,
        &groove,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("cut groove");
    assert!((mass::volume(&grooved) - (30.0 * 20.0 * 12.0 - 3.0 * 20.0 * 4.0)).abs() < 1e-3);

    // Outward offset by +2.0 mm: the opposing groove walls at x=13.5 and x=16.5 move outward into
    // the groove by 2 mm each (meeting/overlapping at x=15), filling the groove flush to z=14!
    // Outer envelope becomes [-2, 32] x [-2, 22] x [-2, 14] = 34 * 24 * 16 = 13_056!
    let expanded = offset_solid(&grooved, 2.0, Tolerance::default())
        .expect("outward offset trims narrow groove");
    let expected_vol = 34.0 * 24.0 * 16.0;
    assert_watertight_and_volume(
        &expanded,
        expected_vol,
        1e-2,
        "outward offset narrow groove",
    );

    // Regression (Codex P2): rotating the grooved solid 45 degrees about Z moves its outer convex
    // corners by `sqrt(2) * d` along world axes. Outward offset must be orientation-independent
    // and match the exact same analytical volume without clipping at `aabb + d`.
    let rot_z45 = |x: f64, y: f64| -> Point2 {
        let c = std::f64::consts::FRAC_1_SQRT_2;
        Point2::new(x * c - y * c, x * c + y * c)
    };
    let rot_block = extrude_on(
        &Profile::polyline(&[
            rot_z45(0.0, 0.0),
            rot_z45(30.0, 0.0),
            rot_z45(30.0, 20.0),
            rot_z45(0.0, 20.0),
        ])
        .expect("rotated block profile"),
        Plane::new(
            Point3::new(0.0, 0.0, 6.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(6.0),
        Limit::offset(6.0),
        Tolerance::default(),
    )
    .expect("rotated block");
    let rot_groove = extrude_on(
        &Profile::polyline(&[
            rot_z45(13.5, -1.0),
            rot_z45(16.5, -1.0),
            rot_z45(16.5, 21.0),
            rot_z45(13.5, 21.0),
        ])
        .expect("rotated groove profile"),
        Plane::new(
            Point3::new(0.0, 0.0, 11.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(3.0),
        Limit::offset(3.0),
        Tolerance::default(),
    )
    .expect("rotated groove");
    let rot_grooved = combine_bodies(
        &rot_block,
        &rot_groove,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("cut rotated groove");
    let rot_expanded = offset_solid(&rot_grooved, 2.0, Tolerance::default())
        .expect("45-degree rotated outward offset trims narrow groove");
    assert_watertight_and_volume(
        &rot_expanded,
        expected_vol,
        1e-2,
        "45-degree rotated outward offset narrow groove",
    );
}

#[test]
fn shell_stepped_bracket_with_offcenter_bore_seam_beyond_cavity() {
    // Regression (Codex P2): place a through-bore (`r = 3.0`) near the +X wall (`cx = 32.0` inside
    // `x in [0, 40]`, `wall = 3.0`). The expanded bore sleeve has radius `6.0` so its +X seam
    // vertex sits at `x = 38.0`, strictly outside the inset cavity (`x in [3.0, 37.0]`), while the
    // sleeve's -X arc penetrates deep into the cavity (`x = 26.0..37.0`). Conservative curved AABB
    // bounds must keep the sleeve subtraction active so the wall around the bore is preserved.
    let base = box_from_bounds(0.0, 40.0, 0.0, 20.0, 0.0, 20.0);
    let step = box_from_bounds(0.0, 14.0, 0.0, 20.0, 20.0, 22.0);
    let bracket = combine_bodies(&base, &step, BooleanOperation::Union, Tolerance::default())
        .expect("stepped bracket");
    let bore_plane = Plane::new(
        Point3::new(32.0, 10.0, 10.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let bore_tool = extrude_on(
        &Profile::circle(3.0),
        bore_plane,
        Limit::offset(15.0),
        Limit::offset(15.0),
        Tolerance::default(),
    )
    .expect("off-center bore tool");
    let bored = combine_bodies(
        &bracket,
        &bore_tool,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("off-center through bore");

    let bottom = find_plane_face_at(
        &bored,
        Vector3::new(0.0, 0.0, -1.0),
        Point3::new(20.0, 10.0, 0.0),
    );
    let wall = 3.0;
    let shelled = shell_faces(&bored, &[bottom], wall, Tolerance::default())
        .expect("shell stepped bracket with off-center bore");

    // Analytical volume:
    //   Outer bored volume = 40*20*20 + 14*20*2 - PI*3^2*20
    //   Cavity = [3, 37] x [3, 17] x [0, 17] minus the portion of the `r=6` bore sleeve
    //   (`cx=32, cy=10`) inside `[3, 37]`: circle of radius 6 centered at x=32 has a cap of width
    //   `6 - 5 = 1` beyond `x=37`, area = PI*36 - (36*acos(5/6) - 5*sqrt(11)).
    let r_sleeve = 6.0_f64;
    let d_cut = 5.0_f64;
    let cap_outside = r_sleeve * r_sleeve * (d_cut / r_sleeve).acos()
        - d_cut * (r_sleeve * r_sleeve - d_cut * d_cut).sqrt();
    let sleeve_inside_cavity = PI * r_sleeve * r_sleeve - cap_outside;
    let expected_cavity = (34.0 * 14.0 - sleeve_inside_cavity) * 17.0 + (14.0 - 6.0) * 14.0 * 2.0;
    let expected_vol = (40.0 * 20.0 * 20.0 + 14.0 * 20.0 * 2.0 - PI * 9.0 * 20.0) - expected_cavity;
    assert_watertight_and_volume(
        &shelled,
        expected_vol,
        0.5,
        "stepped bored bracket with bore seam outside inset cavity",
    );
}

#[test]
fn outward_offset_preserves_wide_through_hole_while_trimming_narrow_groove() {
    // Regression (Codex P2): planar solid with both a narrow 3 mm groove (fills flush at d=2.0)
    // AND a wide 8 x 10 mm rectangular through-hole well clear of the groove. Outward local
    // trimming must preserve the internal hole loop in the top/bottom outward slabs so the hole
    // shrinks to 4 x 6 mm instead of being capped shut.
    let block = box_from_bounds(0.0, 30.0, 0.0, 20.0, 0.0, 12.0);
    let groove = box_from_bounds(6.5, 9.5, -1.0, 21.0, 8.0, 14.0);
    let hole = box_from_bounds(18.0, 26.0, 5.0, 15.0, -1.0, 14.0);
    let grooved = combine_bodies(
        &block,
        &groove,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("cut narrow groove");
    let grooved_holed = combine_bodies(
        &grooved,
        &hole,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("cut wide rectangular through-hole");

    let expanded = offset_solid(&grooved_holed, 2.0, Tolerance::default())
        .expect("outward offset trims groove and shrinks wide hole");
    // Outer envelope [-2, 32] x [-2, 22] x [-2, 14] = 13_056 minus shrunk through-hole
    // [20, 24] x [7, 13] x [-2, 14] = 4 * 6 * 16 = 384 -> 12_672 mm^3.
    let expected_vol = 34.0 * 24.0 * 16.0 - 4.0 * 6.0 * 16.0;
    assert_watertight_and_volume(
        &expanded,
        expected_vol,
        1e-2,
        "outward offset narrow groove + shrunk wide through-hole",
    );
}

#[test]
fn outward_offset_refuses_acute_wedge_miter_instead_of_silently_clipping() {
    // Regression (Codex P2): a convex 20-degree acute wedge requires miter extension
    // `d / tan(10 deg) ~= 5.6713 * d` (and square-ended extruded slabs cannot represent acute
    // `< 90 deg` convex miters without overhanging or clipping). Outward local trimming must
    // refuse explicitly rather than silently clamping the miter and returning altered geometry.
    let angle = 20.0_f64.to_radians();
    let h = 12.0_f64;
    let tip_x = 30.0 + h / angle.tan();
    let wedge_profile = Profile::polyline(&[
        Point2::new(0.0, 0.0),
        Point2::new(tip_x, 0.0),
        Point2::new(30.0, h),
        Point2::new(0.0, h),
    ])
    .expect("20-deg wedge profile");
    let wedge = extrude_on(
        &wedge_profile,
        Plane::new(
            Point3::new(0.0, 10.0, 0.0),
            Vector3::new(0.0, -1.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("extrude 20-deg wedge");
    let groove = box_from_bounds(13.5, 16.5, -1.0, 21.0, 8.0, 14.0);
    let grooved_wedge = combine_bodies(
        &wedge,
        &groove,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("cut groove in 20-deg wedge");

    assert!(
        offset_solid(&grooved_wedge, 2.0, Tolerance::default()).is_err(),
        "acute 20-degree convex wedge must be explicitly refused rather than silently clipped"
    );
}

#[test]
fn shell_refuses_partial_sector_quarter_cylinder_corner_instead_of_adding_360_wall() {
    // Regression (Codex P2): a bracket with a narrow 4 mm top rib (< 2 * wall = 6 mm, forcing the
    // 3D local-trimming fallback) AND a 90-degree quarter-cylinder rounded exterior corner
    // (R = 6 mm > wall = 3 mm, so curvature does not collapse). Local slab trimming must
    // explicitly refuse the partial-sector cylinder rather than subtracting a full 360-degree tube
    // that leaves phantom internal walls.
    let base = box_from_bounds(0.0, 40.0, 0.0, 20.0, 0.0, 20.0);
    let narrow_rib = box_from_bounds(16.0, 20.0, 0.0, 20.0, 20.0, 26.0);
    let bracket = combine_bodies(
        &base,
        &narrow_rib,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("ribbed bracket");
    let corner_edge = bracket
        .edges
        .iter()
        .find(|e| {
            let (Some(a), Some(b)) = (bracket.vertex(e.vertices[0]), bracket.vertex(e.vertices[1]))
            else {
                return false;
            };
            (a.point.x - 40.0).abs() < 1e-4
                && (b.point.x - 40.0).abs() < 1e-4
                && a.point.y.abs() < 1e-4
                && b.point.y.abs() < 1e-4
                && (a.point.z - b.point.z).abs() > 15.0
        })
        .expect("far vertical corner edge")
        .id;
    let rounded = fillet_edges(&bracket, &[corner_edge], 6.0, Tolerance::default())
        .expect("fillet quarter-cylinder corner")
        .body;
    let bottom = find_plane_face_at(
        &rounded,
        Vector3::new(0.0, 0.0, -1.0),
        Point3::new(20.0, 10.0, 0.0),
    );
    assert!(
        shell_faces(&rounded, &[bottom], 3.0, Tolerance::default()).is_err(),
        "partial-sector quarter-cylinder corner must be refused rather than fabricated as 360-deg tube"
    );
}

#[test]
fn shell_stepped_bracket_with_split_rim_cylindrical_boss_opens_cavity_into_boss() {
    // Regression (Codex P2): bracket with a narrow 4 mm top rib (< 2 * wall = 6 mm, forcing the
    // 3D local-trimming fallback) AND a wide cylindrical boss (R = 7 mm > wall = 3 mm) whose base
    // rim consists of two 180-degree semicircular edges (`loop_.coedges.len() == 2`). The deck
    // wall slab must recognize the split coaxial circular rim as one opening so the cavity rises
    // cleanly into the boss with no unwanted diaphragm.
    let base = box_from_bounds(0.0, 40.0, 0.0, 20.0, 0.0, 16.0);
    let narrow_rib = box_from_bounds(4.0, 8.0, 0.0, 20.0, 16.0, 22.0);
    let ribbed = combine_bodies(
        &base,
        &narrow_rib,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("ribbed base");

    let boss_profile = Profile::from_segments(vec![
        Segment::Arc {
            centre: Point2::new(0.0, 0.0),
            radius: 7.0,
            from: Point2::new(7.0, 0.0),
            to: Point2::new(-7.0, 0.0),
            turn: Turn::Ccw,
        },
        Segment::Arc {
            centre: Point2::new(0.0, 0.0),
            radius: 7.0,
            from: Point2::new(-7.0, 0.0),
            to: Point2::new(7.0, 0.0),
            turn: Turn::Ccw,
        },
    ]);
    let boss = extrude_on(
        &boss_profile,
        Plane::new(
            Point3::new(28.0, 10.0, 21.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("split-rim cylindrical boss");
    let part = combine_bodies(
        &ribbed,
        &boss,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("union split-rim boss");

    // Verify the top deck at z=16 indeed carries a 2-edge internal rim loop around the boss.
    let has_split_boss_loop = part.shells.iter().flat_map(|s| &s.faces).any(|f| {
        matches!(part.surface(f.surface), Some(SurfaceDef::Plane { origin, .. }) if (origin.z - 16.0).abs() < 1e-4)
            && f.loops.iter().skip(1).any(|l| l.coedges.len() >= 2)
    });
    assert!(
        has_split_boss_loop,
        "test fixture must have a split (>= 2 coedge) circular boss rim on the z=16 deck"
    );

    let bottom = find_plane_face_at(
        &part,
        Vector3::new(0.0, 0.0, -1.0),
        Point3::new(20.0, 10.0, 0.0),
    );
    let wall = 3.0;
    let shelled = shell_faces(&part, &[bottom], wall, Tolerance::default())
        .expect("shell ribbed bracket with split-rim cylindrical boss");

    // Analytical volume:
    //   Outer = 40*20*16 + 4*20*6 + PI*7^2*10
    //   Cavity = base inset (34*14*13) + boss cavity (PI*(7-3)^2 * (23 - 13)) with NO diaphragm!
    //   (If a 3 mm diaphragm were mistakenly left across z in [13, 16], volume would be +150.8 mm^3
    //    higher, or +502.7 mm^3 higher if the whole boss stayed solid!)
    let outer_vol = 40.0 * 20.0 * 16.0 + 4.0 * 20.0 * 6.0 + PI * 49.0 * 10.0;
    let cavity_vol = 34.0 * 14.0 * 13.0 + PI * 16.0 * 10.0;
    let expected_vol = outer_vol - cavity_vol;
    assert_watertight_and_volume(
        &shelled,
        expected_vol,
        0.5,
        "ribbed bracket with split-rim cylindrical boss (no diaphragm)",
    );
}

#[test]
fn shell_honestly_refuses_macroscopic_wall_collapse_and_curvature_collapse() {
    // 1. Macroscopic wall-through-wall collapse: 10x10x10 box with wall = 6.0 mm (> 5.0 mm half-width).
    let small_box = box_from_bounds(0.0, 10.0, 0.0, 10.0, 0.0, 10.0);
    assert!(
        shell_faces(&small_box, &[], 6.0, Tolerance::default()).is_err(),
        "macroscopic wall-through-wall collapse must be refused"
    );

    // 2. Stepped bracket where BOTH base and step are thinner than 2 * wall -> macroscopic collapse!
    let thin_base = box_from_bounds(0.0, 30.0, 0.0, 4.0, 0.0, 10.0);
    let thin_step = box_from_bounds(0.0, 10.0, 0.0, 4.0, 10.0, 12.0);
    let thin_bracket = combine_bodies(
        &thin_base,
        &thin_step,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("thin bracket");
    assert!(
        shell_faces(&thin_bracket, &[], 2.5, Tolerance::default()).is_err(),
        "macroscopic collapse of entire thin bracket must be refused"
    );

    // 3. Curvature collapse: convex fillet of radius 2.0 shelled with wall = 2.5 >= 2.0 MUST refuse!
    let bx = box_from_bounds(0.0, 30.0, 0.0, 30.0, 0.0, 20.0);
    let top = find_plane_face_at(
        &bx,
        Vector3::new(0.0, 0.0, 1.0),
        Point3::new(15.0, 15.0, 20.0),
    );
    let right = find_plane_face_at(
        &bx,
        Vector3::new(1.0, 0.0, 0.0),
        Point3::new(30.0, 15.0, 10.0),
    );
    let edge = bx
        .edges
        .iter()
        .find(|e| {
            let fs = bx.faces_of_edge(e.id);
            fs.contains(&top) && fs.contains(&right)
        })
        .expect("shared edge")
        .id;
    let filleted = fillet_edges(&bx, &[edge], 2.0, Tolerance::default())
        .expect("fillet box")
        .body;
    assert!(
        shell(
            &filleted,
            &ShellParams {
                id: String::new(),
                wall: 2.5,
                open: Some("bottom".to_owned()),
                face_ids: None,
                selector: None,
            },
            Tolerance::default(),
        )
        .is_err(),
        "curvature collapse on r=2.0 fillet with wall=2.5 must be refused"
    );
}

#[test]
fn shell_refuses_tapered_boss_internal_opening_instead_of_uniform_erosion() {
    // Regression (Codex P2): planar block with a narrow 4 mm rib (< 2 * wall = 6 mm, forcing the
    // 3D local-trimming fallback) AND a tapered planar boss (`x +/- 0.5*(z - 14) = const`) sitting
    // strictly inside the top deck as an internal opening loop. Uniformly eroding that opening by
    // `wall` would leave a thickened ledge; local trimming must explicitly refuse non-perpendicular
    // internal opening walls instead of returning altered geometry.
    let base = box_from_bounds(0.0, 40.0, 0.0, 24.0, 0.0, 14.0);
    let narrow_rib = box_from_bounds(4.0, 8.0, 0.0, 24.0, 14.0, 20.0);
    let ribbed = combine_bodies(
        &base,
        &narrow_rib,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("ribbed base");

    let xz_plane = Plane::new(
        Point3::new(0.0, 12.0, 0.0),
        Vector3::new(0.0, -1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let trap = [
        Point2::new(16.0, 14.0),
        Point2::new(32.0, 14.0),
        Point2::new(29.0, 20.0),
        Point2::new(19.0, 20.0),
    ];
    let tapered_boss = extrude_on(
        &Profile::polyline(&trap).expect("trapezoid profile"),
        xz_plane,
        Limit::offset(8.0),
        Limit::offset(8.0),
        Tolerance::default(),
    )
    .expect("tapered boss");
    let solid = combine_bodies(
        &ribbed,
        &tapered_boss,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("ribbed base with tapered boss");

    let bottom = find_plane_face_at(
        &solid,
        Vector3::new(0.0, 0.0, -1.0),
        Point3::new(20.0, 12.0, 0.0),
    );
    assert!(
        shell_faces(&solid, &[bottom], 3.0, Tolerance::default()).is_err(),
        "non-perpendicular tapered boss internal opening must be refused rather than uniformly eroded"
    );
}
