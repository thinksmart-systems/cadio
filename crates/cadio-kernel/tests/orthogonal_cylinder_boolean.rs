//! Mechanical CAD Boolean & post-Boolean closure suite (Track B1/B2):
//! - Orthogonal cylinder-cylinder Union / Removal (unequal and equal radii)
//! - Coplanar face-sharing Union / Removal (L-bracket, rabbet step, stepped shaft)
//! - Cross-drilled hollow cylinder (piston skirt + wrist-pin bore both through-seam and off-seam)
//! - Oblique 45-degree V-Twin cylinder union
//! - Post-Boolean `fillet_edges` / `chamfer_edges` on straight edges and circular rims

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "integration tests")]

use std::f64::consts::PI;

use cadio_kernel::blend::{chamfer_edges, fillet_edges};
use cadio_kernel::capability::BooleanOperation;
use cadio_kernel::mass::volume;
use cadio_kernel::solid_boolean::combine_bodies;
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_kernel::validate::validate;
use cadio_kernel::{Limit, extrude_on};
use cadio_model::{Body, CurveDef, EntityId, Plane, Point3, Profile, Tolerance, Vector3};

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

fn assert_valid_closed(label: &str, body: &Body) -> f64 {
    let v = validate(body);
    assert!(v.is_ok(), "{label}: validate failed: {v:?}");
    let mesh = tessellate(body, Tolerance::default()).expect("tessellate");
    assert!(is_closed(&mesh), "{label}: mesh is not closed");
    mesh_volume(&mesh)
}

#[test]
fn orthogonal_unequal_cylinders_union_and_cut() {
    let main_cyl = cyl_z(0.0, 0.0, -20.0, 20.0, 10.0);
    let cross_cyl = cyl_x(-16.0, 16.0, 0.0, 0.0, 4.0);

    let r_big = 10.0_f64;
    let r_small = 4.0_f64;
    let n = 2000;
    let dy = (2.0 * r_small) / (n as f64);
    let v_int: f64 = (0..n)
        .map(|i| {
            let y = -r_small + (i as f64 + 0.5) * dy;
            4.0 * (r_small * r_small - y * y).sqrt() * (r_big * r_big - y * y).sqrt() * dy
        })
        .sum();
    let v_main = PI * r_big * r_big * 40.0;
    let v_cross = PI * r_small * r_small * 32.0;

    let cut_body = combine_bodies(
        &main_cyl,
        &cross_cyl,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("orthogonal unequal cylinder cut");
    let v_cut = assert_valid_closed("orthogonal_unequal_cut", &cut_body);
    let expected_cut = v_main - v_int;
    assert!(
        (v_cut - expected_cut).abs() / expected_cut < 1e-2,
        "cut volume {v_cut} vs expected {expected_cut}"
    );

    let union_body = combine_bodies(
        &main_cyl,
        &cross_cyl,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("orthogonal unequal cylinder union");
    let v_union = assert_valid_closed("orthogonal_unequal_union", &union_body);
    let expected_union = v_main + v_cross - v_int;
    assert!(
        (v_union - expected_union).abs() / expected_union < 1e-2,
        "union volume {v_union} vs expected {expected_union}"
    );
}

#[test]
fn orthogonal_equal_cylinders_union_and_cut() {
    let a = cyl_z(0.0, 0.0, -10.0, 10.0, 5.0);
    let b = cyl_x(-10.0, 10.0, 0.0, 0.0, 5.0);
    let v_cyl = PI * 25.0 * 20.0;
    let v_steinmetz = 16.0 / 3.0 * 125.0;

    let union_body = combine_bodies(&a, &b, BooleanOperation::Union, Tolerance::default())
        .expect("equal orthogonal cylinder union");
    let v_u = assert_valid_closed("equal_orth_union", &union_body);
    let exp_u = 2.0 * v_cyl - v_steinmetz;
    assert!(
        (v_u - exp_u).abs() / exp_u < 1e-2,
        "equal union {v_u} vs {exp_u}"
    );

    let cut_body = combine_bodies(&a, &b, BooleanOperation::Removal, Tolerance::default())
        .expect("equal orthogonal cylinder cut");
    let v_c = assert_valid_closed("equal_orth_cut", &cut_body);
    let exp_c = v_cyl - v_steinmetz;
    assert!(
        (v_c - exp_c).abs() / exp_c < 1e-2,
        "equal cut {v_c} vs {exp_c}"
    );
}

#[test]
fn coplanar_box_and_stepped_shaft_booleans() {
    // 1. Coplanar L-bracket union (two boxes sharing z=0, y=0..10, x=0..5)
    let base = box_body(0.0, 0.0, 0.0, 20.0, 10.0, 5.0);
    let wall = box_body(0.0, 0.0, 0.0, 5.0, 10.0, 20.0);
    let l_bracket = combine_bodies(&base, &wall, BooleanOperation::Union, Tolerance::default())
        .expect("coplanar L-bracket union");
    let v_l = assert_valid_closed("coplanar_l_bracket", &l_bracket);
    let exp_l = 20.0 * 10.0 * 5.0 + 5.0 * 10.0 * 15.0;
    assert!((v_l - exp_l).abs() < 1e-3, "L-bracket {v_l} vs {exp_l}");

    // 2. Coplanar rabbet cut (sharing z=top, x=0, y=0..10)
    let block = box_body(0.0, 0.0, 0.0, 20.0, 10.0, 10.0);
    let notch = box_body(0.0, 0.0, 5.0, 8.0, 10.0, 5.0);
    let rabbet = combine_bodies(
        &block,
        &notch,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("coplanar rabbet cut");
    let v_r = assert_valid_closed("coplanar_rabbet", &rabbet);
    let exp_r = 2000.0 - 400.0;
    assert!((v_r - exp_r).abs() < 1e-3, "rabbet {v_r} vs {exp_r}");

    // 3. Stepped shaft: coaxial cylinders meeting on z=0 plane (touching coplanar cap)
    let big = cyl_z(0.0, 0.0, -10.0, 0.0, 12.0);
    let small = cyl_z(0.0, 0.0, 0.0, 15.0, 7.0);
    let shaft = combine_bodies(&big, &small, BooleanOperation::Union, Tolerance::default())
        .expect("stepped shaft touching-cap union");
    let v_s = assert_valid_closed("stepped_shaft", &shaft);
    let exp_s = PI * 144.0 * 10.0 + PI * 49.0 * 15.0;
    assert!((v_s - exp_s).abs() / exp_s < 1e-2, "shaft {v_s} vs {exp_s}");
}

#[test]
fn cross_drilled_hollow_piston_through_seam_and_off_seam() {
    let outer = cyl_z(0.0, 0.0, 0.0, 40.0, 22.0);
    let inner_cavity = cyl_z(0.0, 0.0, -2.0, 32.0, 17.0);
    let skirt = combine_bodies(
        &outer,
        &inner_cavity,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("piston skirt cavity");

    // Analytic volume of hollow skirt minus orthogonal R=6 wrist-pin bore through both walls.
    let r_out = 22.0_f64;
    let r_in = 17.0_f64;
    let r_pin = 6.0_f64;
    let n = 2000;
    let dy = (2.0 * r_pin) / (n as f64);
    let v_pin_out: f64 = (0..n)
        .map(|i| {
            let y = -r_pin + (i as f64 + 0.5) * dy;
            4.0 * (r_pin * r_pin - y * y).sqrt() * (r_out * r_out - y * y).sqrt() * dy
        })
        .sum();
    let v_pin_in: f64 = (0..n)
        .map(|i| {
            let y = -r_pin + (i as f64 + 0.5) * dy;
            4.0 * (r_pin * r_pin - y * y).sqrt() * (r_in * r_in - y * y).sqrt() * dy
        })
        .sum();
    let expected_vol = PI * r_out * r_out * 40.0 - PI * r_in * r_in * 32.0 - (v_pin_out - v_pin_in);

    // 1. Cross-drilled along X (pierces outer cylinder's theta=0 seam directly)
    let wrist_pin_x = cyl_x(-26.0, 26.0, 0.0, 16.0, r_pin);
    let piston_x = combine_bodies(
        &skirt,
        &wrist_pin_x,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("cross-drilled hollow piston along X");
    let vx = assert_valid_closed("hollow_piston_x", &piston_x);
    assert!(
        (vx - expected_vol).abs() / expected_vol < 5e-3,
        "piston_x volume {vx:.2} vs expected {expected_vol:.2}"
    );

    // 2. Cross-drilled along Y (avoids seam, exercises two internal hole loops)
    let wrist_pin_y = extrude_on(
        &Profile::circle(r_pin),
        Plane::new(
            Point3::new(0.0, 0.0, 16.0),
            Vector3::new(0.0, 1.0, 0.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(26.0),
        Limit::offset(26.0),
        Tolerance::default(),
    )
    .expect("wrist_pin_y");
    let piston_y = combine_bodies(
        &skirt,
        &wrist_pin_y,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("cross-drilled hollow piston along Y");
    let vy = assert_valid_closed("hollow_piston_y", &piston_y);
    assert!(
        (vy - expected_vol).abs() / expected_vol < 5e-3,
        "piston_y volume {vy:.2} vs expected {expected_vol:.2}"
    );
    assert!(
        (vx - vy).abs() / expected_vol < 1e-4,
        "seam-piercing and off-seam pistons must agree: {vx:.2} vs {vy:.2}"
    );
}

#[test]
fn v_twin_crankcase_and_angled_barrels_union_closes_cleanly() {
    let crankcase = box_body(-32.0, -20.0, -18.0, 64.0, 40.0, 36.0);
    let angle = 22.5_f64.to_radians();
    let bank_l = extrude_on(
        &Profile::circle(12.0),
        Plane::new(
            Point3::new(-14.0, 0.0, 0.0),
            Vector3::new(0.0, -angle.sin(), angle.cos()),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(42.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("bank_l");
    let bank_r = extrude_on(
        &Profile::circle(12.0),
        Plane::new(
            Point3::new(14.0, 0.0, 0.0),
            Vector3::new(0.0, angle.sin(), angle.cos()),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(42.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("bank_r");
    let with_l = combine_bodies(
        &crankcase,
        &bank_l,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("crankcase + bank_l");
    let v_twin = combine_bodies(
        &with_l,
        &bank_r,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("crankcase + bank_l + bank_r");
    let vol = assert_valid_closed("v_twin_crankcase", &v_twin);
    let case_vol = 64.0 * 40.0 * 36.0;
    assert!(
        vol > case_vol,
        "V-Twin crankcase + barrels volume {vol:.2} should exceed crankcase {case_vol:.2}"
    );
}

#[test]
fn post_boolean_fillet_and_chamfer_on_straight_and_circular_edges() {
    // 1. Hollow cylinder (tube): fillet & chamfer top outer rim
    let outer = cyl_z(0.0, 0.0, 0.0, 20.0, 12.0);
    let inner = cyl_z(0.0, 0.0, -2.0, 22.0, 7.0);
    let tube = combine_bodies(
        &outer,
        &inner,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("hollow tube cut");
    assert_valid_closed("tube", &tube);

    let outer_top_rim: Vec<EntityId> = tube
        .edges
        .iter()
        .filter(|e| {
            matches!(
                tube.curve(e.curve),
                Some(CurveDef::Circle { centre, radius, .. })
                    if (centre.z - 20.0).abs() < 1e-3 && (*radius - 12.0).abs() < 1e-3
            )
        })
        .map(|e| e.id)
        .collect();
    assert!(!outer_top_rim.is_empty(), "expected outer top rim circle");
    let filleted_tube = fillet_edges(&tube, &outer_top_rim, 1.5, Tolerance::default())
        .expect("fillet outer top rim of hollow tube");
    let v_ft = assert_valid_closed("filleted_tube", &filleted_tube.body);
    assert!(v_ft < volume(&tube), "fillet must remove corner material");

    let chamfered_tube = chamfer_edges(&tube, &outer_top_rim, 1.5, Tolerance::default())
        .expect("chamfer outer top rim of hollow tube");
    let v_ct = assert_valid_closed("chamfered_tube", &chamfered_tube.body);
    assert!(v_ct < volume(&tube), "chamfer must remove corner material");

    // 2. Post-Boolean L-bracket concave inner fillet
    let base = box_body(0.0, 0.0, 0.0, 20.0, 10.0, 5.0);
    let wall = box_body(0.0, 0.0, 0.0, 5.0, 10.0, 20.0);
    let l_bracket = combine_bodies(&base, &wall, BooleanOperation::Union, Tolerance::default())
        .expect("L-bracket");
    let inner_corner: Vec<EntityId> = l_bracket
        .edges
        .iter()
        .filter(|e| {
            let p0 = l_bracket.vertex(e.vertices[0]).unwrap().point;
            let p1 = l_bracket.vertex(e.vertices[1]).unwrap().point;
            (p0.x - 5.0).abs() < 1e-3
                && (p1.x - 5.0).abs() < 1e-3
                && (p0.z - 5.0).abs() < 1e-3
                && (p1.z - 5.0).abs() < 1e-3
        })
        .map(|e| e.id)
        .collect();
    assert_eq!(inner_corner.len(), 1, "expected 1 inner corner edge");
    let filleted_l = fillet_edges(&l_bracket, &inner_corner, 1.5, Tolerance::default())
        .expect("concave inner fillet on post-boolean L-bracket");
    assert_valid_closed("filleted_l_bracket", &filleted_l.body);

    // 3. Concave boss-on-plate base rim fillet & through-hole top rim fillet
    let plate = box_body(-25.0, -25.0, 0.0, 50.0, 50.0, 8.0);
    let boss = cyl_z(0.0, 0.0, 4.0, 24.0, 10.0);
    let plate_boss = combine_bodies(&plate, &boss, BooleanOperation::Union, Tolerance::default())
        .expect("plate + boss");
    let boss_base_rim: Vec<EntityId> = plate_boss
        .edges
        .iter()
        .filter(|e| {
            matches!(
                plate_boss.curve(e.curve),
                Some(CurveDef::Circle { centre, radius, .. })
                    if (centre.z - 8.0).abs() < 1e-3 && (*radius - 10.0).abs() < 1e-3
            )
        })
        .map(|e| e.id)
        .collect();
    let boss_fillet = fillet_edges(&plate_boss, &boss_base_rim, 2.0, Tolerance::default())
        .expect("concave boss-on-plate base rim fillet");
    assert_valid_closed("boss_base_fillet", &boss_fillet.body);

    let hole_tool = cyl_z(0.0, 0.0, -2.0, 12.0, 8.0);
    let holed = combine_bodies(
        &plate,
        &hole_tool,
        BooleanOperation::Removal,
        Tolerance::default(),
    )
    .expect("plate - hole");
    let hole_top_rim: Vec<EntityId> = holed
        .edges
        .iter()
        .filter(|e| {
            matches!(
                holed.curve(e.curve),
                Some(CurveDef::Circle { centre, radius, .. })
                    if (centre.z - 8.0).abs() < 1e-3 && (*radius - 8.0).abs() < 1e-3
            )
        })
        .map(|e| e.id)
        .collect();
    let hole_fillet = fillet_edges(&holed, &hole_top_rim, 1.5, Tolerance::default())
        .expect("through-hole top rim fillet");
    assert_valid_closed("hole_top_fillet", &hole_fillet.body);
}
