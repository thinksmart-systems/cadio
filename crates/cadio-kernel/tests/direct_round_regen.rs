//! Blend regeneration after direct face push/pull, translation, and face replacement.
//!
//! Verifies analytical fillet & chamfer regeneration across:
//! - Multi-edge fillet chains (2 adjacent edges, 4-edge closed top loop) and 3-edge spherical
//!   corners under `offset_faces`, `move_faces`, and `replace_face` (parallel & tilted planes),
//! - Stepped brackets with concave + convex fillets,
//! - Cylindrical bosses and bored plates with closed toroidal rim fillets and conical rim chamfers
//!   when moving/offsetting/replacing either the planar cap or the cylindrical wall/bore,
//! - Planar chamfers on outward offset, move, and replace,
//! - Honest refusals when a direct edit collapses a round to zero or breaks support topology.

#![allow(clippy::expect_used, reason = "integration test assertions")]

use std::f64::consts::PI;

use cadio_kernel::blend::{chamfer_edges, chamfer_edges_asymmetric, fillet_edges};
use cadio_kernel::boolean::{Hole, cut_through_hole};
use cadio_kernel::capability::{BooleanOperation, Limit};
use cadio_kernel::direct::{
    move_faces, move_faces_journalled, offset_faces, offset_faces_journalled, replace_face,
    replace_face_journalled,
};
use cadio_kernel::extrude::{extrude, extrude_on};
use cadio_kernel::revolve::revolve;
use cadio_kernel::solid_boolean::combine_bodies;
use cadio_kernel::validate::validate;
use cadio_kernel::{is_closed, mass, tessellate};
use cadio_model::{
    Axis, Body, EntityId, Face, Plane, Point2, Point3, Profile, Sense, SurfaceDef, Tolerance,
    Vector3,
};

fn make_box(w: f64, d: f64, h: f64) -> Body {
    extrude(
        &Profile::rectangle(w, d),
        Limit::offset(h * 0.5),
        Limit::offset(h * 0.5),
        Tolerance::default(),
    )
    .expect("box")
}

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

fn make_cylinder(r: f64, h: f64) -> Body {
    extrude(
        &Profile::circle(r),
        Limit::offset(h * 0.5),
        Limit::offset(h * 0.5),
        Tolerance::default(),
    )
    .expect("cylinder")
}

fn face_outward_normal(body: &Body, face: &Face) -> Option<Vector3> {
    let SurfaceDef::Plane { normal, .. } = body.surface(face.surface)? else {
        return None;
    };
    let n = normal.normalized()?;
    Some(if face.sense == Sense::Forward {
        n
    } else {
        n * -1.0
    })
}

fn find_plane_by_normal(body: &Body, target: Vector3) -> EntityId {
    let target = target.normalized().expect("unit");
    body.shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| face_outward_normal(body, f).is_some_and(|n| n.dot(target) > 0.99))
        .expect("plane face")
        .id
}

fn find_plane_at(body: &Body, normal: Vector3, point: Point3) -> EntityId {
    let target = normal.normalized().expect("unit");
    body.shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| {
            let Some(SurfaceDef::Plane { origin, normal: n }) = body.surface(f.surface) else {
                return false;
            };
            let n = n.normalized().expect("unit");
            let out = if f.sense == Sense::Forward {
                n
            } else {
                n * -1.0
            };
            out.dot(target) > 0.99 && (point - *origin).dot(out).abs() < 1e-3
        })
        .expect("plane face at point")
        .id
}

fn shared_edge(body: &Body, a: EntityId, b: EntityId) -> EntityId {
    body.edges
        .iter()
        .find(|e| {
            let fs = body.faces_of_edge(e.id);
            fs.contains(&a) && fs.contains(&b)
        })
        .expect("shared edge")
        .id
}

fn assert_valid_watertight(body: &Body, label: &str) {
    assert_eq!(validate(body), Ok(()), "{label}: validate failed");
    let mesh = tessellate(body, Tolerance::default()).expect("tessellate");
    assert!(is_closed(&mesh), "{label}: mesh must be watertight");
}

#[test]
fn multi_edge_fillet_chain_and_four_corner_cap_regenerate_with_preserved_lineage() {
    // 1. Multi-edge collinear fillet chain on a split-wall box (2 fillet faces sharing a cross-section).
    let corners = [
        (-10.0, -5.0),
        (0.0, -5.0),
        (10.0, -5.0),
        (10.0, 5.0),
        (-10.0, 5.0),
    ]
    .map(|(x, y)| Point2::new(x, y));
    let mut split_box = extrude(
        &Profile::polyline(&corners).expect("split box profile"),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("split box");
    split_box.sweep = None;
    let top_s = find_plane_by_normal(&split_box, Vector3::new(0.0, 0.0, 1.0));
    let front_faces: Vec<EntityId> = split_box
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|f| {
            face_outward_normal(&split_box, f)
                .is_some_and(|n| n.dot(Vector3::new(0.0, -1.0, 0.0)) > 0.99)
        })
        .map(|f| f.id)
        .collect();
    assert_eq!(front_faces.len(), 2, "split front wall has two faces");
    let chain_edges: Vec<EntityId> = front_faces
        .iter()
        .map(|&ff| shared_edge(&split_box, top_s, ff))
        .collect();
    let chain_filleted = fillet_edges(&split_box, &chain_edges, 2.0, Tolerance::default())
        .expect("2-edge collinear fillet chain")
        .body;
    assert_valid_watertight(&chain_filleted, "initial 2-edge chain");
    let chain_vol_orig = mass::volume(&chain_filleted);

    let top_cf = find_plane_by_normal(&chain_filleted, Vector3::new(0.0, 0.0, 1.0));
    let (chain_raised, j_chain) = offset_faces_journalled(&chain_filleted, &[top_cf], 3.0)
        .expect("offset top of 2-edge filleted chain");
    assert!(j_chain.is_empty(), "2-edge chain lineage lost: {j_chain:?}");
    assert_valid_watertight(&chain_raised, "2-edge chain after offset");
    assert!(
        (mass::volume(&chain_raised) - (chain_vol_orig + 20.0 * 10.0 * 3.0)).abs() < 1e-4,
        "exact volume after 2-edge chain raise"
    );

    // 2. 8-edge 4-corner filleted cap on a box (4 top edges + 4 vertical edges = 8 cylindrical
    //    fillets + 4 distinct spherical corner patches regenerating in one shot!).
    let bx = make_box(20.0, 20.0, 10.0);
    let top = find_plane_by_normal(&bx, Vector3::new(0.0, 0.0, 1.0));
    let right = find_plane_by_normal(&bx, Vector3::new(1.0, 0.0, 0.0));
    let left = find_plane_by_normal(&bx, Vector3::new(-1.0, 0.0, 0.0));
    let front = find_plane_by_normal(&bx, Vector3::new(0.0, 1.0, 0.0));
    let back = find_plane_by_normal(&bx, Vector3::new(0.0, -1.0, 0.0));

    let cap_edges = [
        shared_edge(&bx, top, right),
        shared_edge(&bx, top, left),
        shared_edge(&bx, top, front),
        shared_edge(&bx, top, back),
        shared_edge(&bx, right, front),
        shared_edge(&bx, front, left),
        shared_edge(&bx, left, back),
        shared_edge(&bx, back, right),
    ];
    let loop_filleted = fillet_edges(&bx, &cap_edges, 2.0, Tolerance::default())
        .expect("8-edge 4-corner cap fillet")
        .body;
    assert_valid_watertight(&loop_filleted, "initial 8-edge 4-corner fillet");
    let sphere_count = loop_filleted
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|f| {
            matches!(
                loop_filleted.surface(f.surface),
                Some(SurfaceDef::Sphere { .. })
            )
        })
        .count();
    assert_eq!(sphere_count, 4, "expected 4 spherical corners");
    let vol_orig = mass::volume(&loop_filleted);

    // Push top face up by +4.0 mm -> vertical fillets lengthen by 4, all 4 spherical corners shift!
    let top_f = find_plane_by_normal(&loop_filleted, Vector3::new(0.0, 0.0, 1.0));
    let (offset_body, journal) = offset_faces_journalled(&loop_filleted, &[top_f], 4.0)
        .expect("offset top of 4-corner filleted box");
    assert!(journal.is_empty(), "4-corner cap lineage lost: {journal:?}");
    assert_valid_watertight(&offset_body, "4-corner cap after offset");
    // Adding 4 mm height adds 4 * (20*20 - 4*(4 - pi)) because all 4 vertical corners are filleted.
    let expected_offset = vol_orig + 4.0 * (400.0 - 4.0 * (4.0 - PI));
    assert!(
        (mass::volume(&offset_body) - expected_offset).abs() < 1e-2,
        "expected {expected_offset}, got {}",
        mass::volume(&offset_body)
    );

    // Move right wall +5.0 mm -> width increases from 20 to 25!
    let right_f = find_plane_by_normal(&loop_filleted, Vector3::new(1.0, 0.0, 0.0));
    let (moved_body, m_journal) =
        move_faces_journalled(&loop_filleted, &[right_f], Vector3::new(5.0, 0.0, 0.0))
            .expect("move right wall of 4-corner filleted box");
    assert!(
        m_journal.is_empty(),
        "4-corner cap move lineage lost: {m_journal:?}"
    );
    assert_valid_watertight(&moved_body, "4-corner cap after move");
    let expected_moved = vol_orig + 5.0 * (20.0 * 10.0 - 2.0 * (4.0 - PI));
    assert!(
        (mass::volume(&moved_body) - expected_moved).abs() < 1e-2,
        "expected {expected_moved}, got {}",
        mass::volume(&moved_body)
    );

    // Honest refusal when pushing top inward collapses the 2.0 mm fillet (height 10 - 8.5 = 1.5 < 2.0).
    assert!(
        offset_faces(&loop_filleted, &[top_f], -8.5).is_err(),
        "collapsing height below fillet radius must refuse"
    );
}

#[test]
fn three_edge_spherical_corner_regenerates_under_offset_move_and_tilted_replace() {
    let bx = make_box(20.0, 20.0, 10.0);
    let top = find_plane_by_normal(&bx, Vector3::new(0.0, 0.0, 1.0));
    let right = find_plane_by_normal(&bx, Vector3::new(1.0, 0.0, 0.0));
    let front = find_plane_by_normal(&bx, Vector3::new(0.0, 1.0, 0.0));

    let corner_edges = [
        shared_edge(&bx, top, right),
        shared_edge(&bx, top, front),
        shared_edge(&bx, right, front),
    ];
    let corner_filleted = fillet_edges(&bx, &corner_edges, 2.0, Tolerance::default())
        .expect("3-edge corner fillet")
        .body;
    assert_valid_watertight(&corner_filleted, "initial 3-edge corner");
    let has_sphere = corner_filleted
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .any(|f| {
            matches!(
                corner_filleted.surface(f.surface),
                Some(SurfaceDef::Sphere { .. })
            )
        });
    assert!(has_sphere, "3-edge corner must produce a spherical patch");
    let vol_orig = mass::volume(&corner_filleted);

    // 1. Offset top face +5.0 mm -> vertical fillet lengthens by 5, spherical corner shifts +5 in Z.
    let top_f = find_plane_by_normal(&corner_filleted, Vector3::new(0.0, 0.0, 1.0));
    let (pushed, j1) = offset_faces_journalled(&corner_filleted, &[top_f], 5.0)
        .expect("offset top with 3-edge corner");
    assert!(j1.is_empty(), "3-edge corner lineage lost: {j1:?}");
    assert_valid_watertight(&pushed, "3-edge corner after offset");
    // Adding 5 mm height adds 5 * (20*20 - (4 - pi)) because the vertical fillet runs along +Z!
    let expected_pushed = vol_orig + 5.0 * (400.0 - (4.0 - PI));
    assert!(
        (mass::volume(&pushed) - expected_pushed).abs() < 1e-3,
        "expected {expected_pushed}, got {}",
        mass::volume(&pushed)
    );

    // 2. Replace top face with a tilted plane (normal slightly pitched in X)!
    let tilted = SurfaceDef::plane(Point3::new(0.0, 0.0, 6.0), Vector3::new(0.1, 0.0, 1.0));
    let (replaced, j2) = replace_face_journalled(&corner_filleted, top_f, tilted, Sense::Forward)
        .expect("replace top with tilted plane on 3-edge corner");
    assert!(j2.is_empty(), "tilted replace lineage lost: {j2:?}");
    assert_valid_watertight(&replaced, "3-edge corner after tilted replace");
    let sphere_after = replaced
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .any(|f| matches!(replaced.surface(f.surface), Some(SurfaceDef::Sphere { .. })));
    assert!(
        sphere_after,
        "spherical corner must regenerate analytically after tilted replace"
    );

    // 3. Honest refusal when moving top down collapses the 2.0 mm fillet.
    assert!(
        move_faces(&corner_filleted, &[top_f], Vector3::new(0.0, 0.0, -9.0)).is_err(),
        "collapsing 3-edge corner must refuse"
    );
}

#[test]
fn stepped_bracket_concave_and_convex_fillets_regenerate_on_step_push_pull() {
    let base = box_from_bounds(0.0, 30.0, 0.0, 20.0, 0.0, 10.0);
    let step = box_from_bounds(0.0, 12.0, 0.0, 20.0, 10.0, 20.0);
    let bracket = combine_bodies(&base, &step, BooleanOperation::Union, Tolerance::default())
        .expect("stepped bracket");

    let step_wall = find_plane_at(
        &bracket,
        Vector3::new(1.0, 0.0, 0.0),
        Point3::new(12.0, 10.0, 15.0),
    );
    let lower_deck = find_plane_at(
        &bracket,
        Vector3::new(0.0, 0.0, 1.0),
        Point3::new(20.0, 10.0, 10.0),
    );
    let upper_deck = find_plane_at(
        &bracket,
        Vector3::new(0.0, 0.0, 1.0),
        Point3::new(6.0, 10.0, 20.0),
    );

    let concave_e = shared_edge(&bracket, step_wall, lower_deck);
    let convex_e = shared_edge(&bracket, step_wall, upper_deck);
    let filleted = fillet_edges(&bracket, &[concave_e, convex_e], 2.0, Tolerance::default())
        .expect("concave + convex fillet on stepped bracket")
        .body;
    assert_valid_watertight(&filleted, "initial filleted stepped bracket");
    let vol_orig = mass::volume(&filleted);

    // Push step wall +4.0 mm in +X -> upper step widens from 12 to 16, adding 4 * 20 * 10 = 800!
    // (Both the r=2 convex loss and r=2 concave gain translate rigidly by +4 in X, so delta V = +800!)
    let step_wall_f = find_plane_at(
        &filleted,
        Vector3::new(1.0, 0.0, 0.0),
        Point3::new(12.0, 10.0, 15.0),
    );
    let (widened, journal) =
        offset_faces_journalled(&filleted, &[step_wall_f], 4.0).expect("push stepped bracket wall");
    assert!(
        journal.is_empty(),
        "stepped bracket lineage lost: {journal:?}"
    );
    assert_valid_watertight(&widened, "stepped bracket after wall push");
    assert!(
        (mass::volume(&widened) - (vol_orig + 800.0)).abs() < 1e-3,
        "expected {}, got {}",
        vol_orig + 800.0,
        mass::volume(&widened)
    );

    // Honest refusal when pushing step wall so far (+17 mm -> leaves only 1 mm lower deck < r=2.0).
    assert!(
        offset_faces(&filleted, &[step_wall_f], 17.0).is_err(),
        "pushing step wall past lower deck clearance must refuse"
    );
}

#[test]
fn toroidal_rim_fillet_regenerates_on_cylinder_and_bored_plate_edits() {
    // 1. Standalone cylinder (r = 10, h = 20) with top toroidal rim fillet (r = 2.0).
    let cyl = make_cylinder(10.0, 20.0);
    let top = find_plane_by_normal(&cyl, Vector3::new(0.0, 0.0, 1.0));
    let wall = cyl
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| matches!(cyl.surface(f.surface), Some(SurfaceDef::Cylinder { .. })))
        .expect("cyl wall")
        .id;
    let rim = shared_edge(&cyl, top, wall);
    let filleted_cyl = fillet_edges(&cyl, &[rim], 2.0, Tolerance::default())
        .expect("cylinder top rim fillet")
        .body;
    assert_valid_watertight(&filleted_cyl, "initial filleted cylinder");
    let vol_cyl_orig = mass::volume(&filleted_cyl);

    // Offset top cap +5.0 mm -> cylinder grows taller by 5, volume increases by pi * 10^2 * 5!
    let top_f = find_plane_by_normal(&filleted_cyl, Vector3::new(0.0, 0.0, 1.0));
    let (taller, j_cyl) = offset_faces_journalled(&filleted_cyl, &[top_f], 5.0)
        .expect("offset top cap of filleted cylinder");
    assert!(j_cyl.is_empty(), "cylinder torus lineage lost: {j_cyl:?}");
    assert_valid_watertight(&taller, "filleted cylinder after top offset");
    assert!(
        (mass::volume(&taller) - (vol_cyl_orig + PI * 100.0 * 5.0)).abs() < 1e-2,
        "exact volume after cylinder top offset"
    );

    // Offset cylindrical wall outward +2.0 mm -> radius grows from 10 to 12, torus major radius
    // updates analytically from 8 to 10!
    let wall_f = filleted_cyl
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| {
            matches!(
                filleted_cyl.surface(f.surface),
                Some(SurfaceDef::Cylinder { .. })
            )
        })
        .expect("cyl wall")
        .id;
    let (wider, j_wall) = offset_faces_journalled(&filleted_cyl, &[wall_f], 2.0)
        .expect("offset wall of filleted cylinder");
    assert!(
        j_wall.is_empty(),
        "cylinder wall torus lineage lost: {j_wall:?}"
    );
    assert_valid_watertight(&wider, "filleted cylinder after wall offset");
    let torus_major = wider
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .find_map(|f| match wider.surface(f.surface) {
            Some(SurfaceDef::Torus {
                major_radius,
                minor_radius,
                ..
            }) => Some((*major_radius, *minor_radius)),
            _ => None,
        })
        .expect("regenerated torus");
    assert!((torus_major.0 - 10.0).abs() < 1e-6);
    assert!((torus_major.1 - 2.0).abs() < 1e-6);

    // Honest refusal when shrinking cylinder radius to r = 1.5 < fillet radius 2.0!
    assert!(
        offset_faces(&filleted_cyl, &[wall_f], -8.5).is_err(),
        "shrinking cylinder radius below fillet radius must refuse"
    );

    // 2. Bored plate (40x40x12, through bore r = 5 at origin) with top bore rim fillet (r = 1.5).
    let plate = make_box(40.0, 40.0, 12.0);
    let bored = cut_through_hole(&plate, Hole::at(0.0, 0.0, 5.0)).expect("bored plate");
    let top_p = find_plane_by_normal(&bored, Vector3::new(0.0, 0.0, 1.0));
    let bore_cyls: Vec<EntityId> = bored
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|f| matches!(bored.surface(f.surface), Some(SurfaceDef::Cylinder { .. })))
        .map(|f| f.id)
        .collect();
    let bore_rim_edges: Vec<EntityId> = bored
        .edges
        .iter()
        .filter(|e| {
            let fs = bored.faces_of_edge(e.id);
            fs.contains(&top_p) && fs.iter().any(|f| bore_cyls.contains(f))
        })
        .map(|e| e.id)
        .collect();
    let filleted_bore = fillet_edges(&bored, &bore_rim_edges, 1.5, Tolerance::default())
        .expect("bore rim fillet")
        .body;
    assert_valid_watertight(&filleted_bore, "initial filleted bored plate");
    let vol_bore_orig = mass::volume(&filleted_bore);

    // Translate the bore cylinder(s) by (+5, 0, 0) inside the plate -> bore & torus shift rigidly,
    // exact same volume!
    let bore_faces_after: Vec<EntityId> = filleted_bore
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|f| {
            matches!(
                filleted_bore.surface(f.surface),
                Some(SurfaceDef::Cylinder { .. })
            )
        })
        .map(|f| f.id)
        .collect();
    let (shifted_bore, j_shift) = move_faces_journalled(
        &filleted_bore,
        &bore_faces_after,
        Vector3::new(5.0, 0.0, 0.0),
    )
    .expect("translate filleted bore");
    assert!(j_shift.is_empty(), "shifted bore lineage lost: {j_shift:?}");
    assert_valid_watertight(&shifted_bore, "shifted filleted bore");
    assert!(
        (mass::volume(&shifted_bore) - vol_bore_orig).abs() < 1e-2,
        "translating bore inside plate preserves exact volume"
    );

    // Push top face of bored plate +3.0 mm via replace_face -> torus follows top face!
    let top_bp = find_plane_by_normal(&filleted_bore, Vector3::new(0.0, 0.0, 1.0));
    let new_top = SurfaceDef::plane(Point3::new(0.0, 0.0, 9.0), Vector3::new(0.0, 0.0, 1.0));
    let (thickened_plate, j_thick) =
        replace_face_journalled(&filleted_bore, top_bp, new_top, Sense::Forward)
            .expect("replace top face of filleted bored plate");
    assert!(
        j_thick.is_empty(),
        "thickened bored plate lineage lost: {j_thick:?}"
    );
    assert_valid_watertight(&thickened_plate, "thickened filleted bored plate");
    let expected_thick = vol_bore_orig + (40.0 * 40.0 - PI * 25.0) * 3.0;
    assert!(
        (mass::volume(&thickened_plate) - expected_thick).abs() < 1e-2,
        "expected {expected_thick}, got {}",
        mass::volume(&thickened_plate)
    );

    // Honest refusal when translating the bore so close to the plate edge (+14 mm: 5 + 1.5 + 14 = 20.5 > 20)
    // that the toroidal rim fillet would run past the plate boundary!
    assert!(
        move_faces(
            &filleted_bore,
            &bore_faces_after,
            Vector3::new(14.0, 0.0, 0.0)
        )
        .is_err(),
        "moving filleted bore into plate edge must refuse"
    );
}

#[test]
fn planar_and_conical_chamfers_regenerate_on_direct_edits_and_refuse_on_collapse() {
    // 1. Planar 3-edge corner chamfer on box (3 edge chamfers + 1 triangular corner chamfer).
    let bx = make_box(20.0, 20.0, 10.0);
    let top = find_plane_by_normal(&bx, Vector3::new(0.0, 0.0, 1.0));
    let right = find_plane_by_normal(&bx, Vector3::new(1.0, 0.0, 0.0));
    let front = find_plane_by_normal(&bx, Vector3::new(0.0, 1.0, 0.0));
    let e1 = shared_edge(&bx, top, right);
    let e2 = shared_edge(&bx, top, front);
    let e3 = shared_edge(&bx, right, front);
    let chamfered = chamfer_edges(&bx, &[e1, e2, e3], 2.0, Tolerance::default())
        .expect("3-edge corner chamfer")
        .body;
    assert_valid_watertight(&chamfered, "initial 3-edge corner chamfer");
    let vol_orig = mass::volume(&chamfered);

    // Outward offset of top face +3.0 mm regenerates all 3 edge chamfers + corner chamfer!
    let top_c = find_plane_by_normal(&chamfered, Vector3::new(0.0, 0.0, 1.0));
    let (raised, j_c) = offset_faces_journalled(&chamfered, &[top_c], 3.0)
        .expect("offset top of 3-edge chamfered box");
    assert!(j_c.is_empty(), "3-edge chamfer lineage lost: {j_c:?}");
    assert_valid_watertight(&raised, "3-edge chamfer after outward offset");
    // Vertical edge (right, front) is chamfered by 2 mm (removes 0.5*2*2 = 2 mm² cross-section).
    let got_raised = mass::volume(&raised);
    let exp_raised = vol_orig + (20.0 * 20.0 - 2.0) * 3.0;
    assert!(
        (got_raised - exp_raised).abs() < 1e-4,
        "exact volume after chamfered top raise: got {got_raised:.6}, expected {exp_raised:.6} (orig {vol_orig:.6})"
    );
    let chamfer_planes = raised
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|f| {
            face_outward_normal(&raised, f).is_some_and(|n| {
                let ax = n.x.abs();
                let ay = n.y.abs();
                let az = n.z.abs();
                ax.max(ay).max(az) < 0.9
            })
        })
        .count();
    assert_eq!(
        chamfer_planes, 3,
        "all 3 bevelled chamfer planes regenerated"
    );

    // Replace top face with plane at z = 7 (box height 12) regenerates chamfers!
    let rep_plane = SurfaceDef::plane(Point3::new(0.0, 0.0, 7.0), Vector3::new(0.0, 0.0, 1.0));
    let (replaced, j_rep) = replace_face_journalled(&chamfered, top_c, rep_plane, Sense::Forward)
        .expect("replace top of chamfered box");
    assert!(j_rep.is_empty(), "replace chamfer lineage lost: {j_rep:?}");
    assert_valid_watertight(&replaced, "3-edge chamfer after replace");
    assert!((mass::volume(&replaced) - (vol_orig + (20.0 * 20.0 - 2.0) * 2.0)).abs() < 1e-4);

    // Honest refusal when replace_face drops height to 1.0 < 2.0 chamfer size!
    let too_low = SurfaceDef::plane(Point3::new(0.0, 0.0, -4.0), Vector3::new(0.0, 0.0, 1.0));
    assert!(
        replace_face(&chamfered, top_c, too_low, Sense::Forward).is_err(),
        "replacing support to collapse chamfer must refuse"
    );

    // 2. Conical rim chamfer on cylinder top (r = 10, h = 20, chamfer = 2.0).
    let cyl = make_cylinder(10.0, 20.0);
    let c_top = find_plane_by_normal(&cyl, Vector3::new(0.0, 0.0, 1.0));
    let c_wall = cyl
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| matches!(cyl.surface(f.surface), Some(SurfaceDef::Cylinder { .. })))
        .expect("cyl wall")
        .id;
    let c_rim = shared_edge(&cyl, c_top, c_wall);
    let cone_chamf = chamfer_edges(&cyl, &[c_rim], 2.0, Tolerance::default())
        .expect("cylinder conical rim chamfer")
        .body;
    assert_valid_watertight(&cone_chamf, "initial conical rim chamfer");
    let cone_vol_orig = mass::volume(&cone_chamf);

    let c_top_f = find_plane_by_normal(&cone_chamf, Vector3::new(0.0, 0.0, 1.0));
    let (cone_raised, j_cone) =
        move_faces_journalled(&cone_chamf, &[c_top_f], Vector3::new(0.0, 0.0, 4.0))
            .expect("move top of chamfered cylinder");
    assert!(
        j_cone.is_empty(),
        "conical chamfer lineage lost: {j_cone:?}"
    );
    assert_valid_watertight(&cone_raised, "conical rim chamfer after move");
    assert!(
        (mass::volume(&cone_raised) - (cone_vol_orig + PI * 100.0 * 4.0)).abs() < 1e-2,
        "exact volume after conical chamfer raise"
    );
}

#[test]
fn asymmetric_chamfer_with_nearby_setbacks_is_not_averaged_to_equal_distance() {
    // Planar asymmetric chamfer (2.0 along top, 2.01 along right): setbacks differ by 0.5%,
    // which is well beyond modeling tolerance and must never be stripped and averaged to 2.005.
    let bx = make_box(20.0, 20.0, 10.0);
    let top = find_plane_by_normal(&bx, Vector3::new(0.0, 0.0, 1.0));
    let right = find_plane_by_normal(&bx, Vector3::new(1.0, 0.0, 0.0));
    let edge = shared_edge(&bx, top, right);

    let asym = chamfer_edges_asymmetric(&bx, &[edge], top, 2.0, 2.01, Tolerance::default())
        .expect("asymmetric planar chamfer")
        .body;
    assert_valid_watertight(&asym, "initial asymmetric planar chamfer");

    let bevel_normal = |body: &Body| -> Vector3 {
        let bevel_face = body
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .find(|f| {
                face_outward_normal(body, f)
                    .is_some_and(|n| n.x.abs().max(n.y.abs()).max(n.z.abs()) < 0.9)
            })
            .expect("bevel face");
        face_outward_normal(body, bevel_face).expect("bevel outward normal")
    };
    let n_orig = bevel_normal(&asym);
    let bisector = Vector3::new(1.0, 0.0, 1.0).normalized().expect("unit");
    let orig_angle_err = n_orig.dot(bisector).clamp(-1.0, 1.0).acos();
    assert!(
        orig_angle_err > 2e-3,
        "asymmetric chamfer normal must differ from 45° bisector, got {orig_angle_err}"
    );

    let top_f = find_plane_by_normal(&asym, Vector3::new(0.0, 0.0, 1.0));
    let raised_off = offset_faces(&asym, &[top_f], 2.0).expect("offset top of asymmetric chamfer");
    assert_valid_watertight(&raised_off, "asymmetric chamfer after outward offset");
    let n_off = bevel_normal(&raised_off);
    assert!(
        (n_off - n_orig).length() < 1e-12,
        "outward offset must preserve exact asymmetric bevel angle (got {n_off:?}, orig {n_orig:?})"
    );

    let raised_mov = move_faces(&asym, &[top_f], Vector3::new(0.0, 0.0, 2.0))
        .expect("move top of asymmetric chamfer");
    assert_valid_watertight(&raised_mov, "asymmetric chamfer after move");
    let n_mov = bevel_normal(&raised_mov);
    assert!(
        (n_mov - n_orig).length() < 1e-12,
        "move must preserve exact asymmetric bevel angle (got {n_mov:?}, orig {n_orig:?})"
    );

    // Conical asymmetric rim bevel (2.0 radial, 2.01 axial) on an R=20 cylinder:
    // must likewise never be treated as equal-distance and averaged to 45° (slope = 1.0).
    let xz_plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, -1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let rev_pts = [
        Point2::new(0.0, 0.0),
        Point2::new(20.0, 0.0),
        Point2::new(20.0, 17.99),
        Point2::new(18.0, 20.0),
        Point2::new(0.0, 20.0),
    ];
    let cone_asym = revolve(
        &Profile::polyline(&rev_pts).expect("asymmetric bevel profile"),
        xz_plane,
        Axis::Z,
        Tolerance::default(),
    )
    .expect("revolved asymmetric bevel cylinder");
    assert_valid_watertight(&cone_asym, "initial asymmetric conical rim bevel");
    let cone_slope = |body: &Body| -> f64 {
        body.shells
            .iter()
            .flat_map(|s| &s.faces)
            .find_map(|f| match body.surface(f.surface) {
                Some(SurfaceDef::Cone { slope, .. }) => Some(slope.abs()),
                _ => None,
            })
            .expect("cone face")
    };
    let s_orig = cone_slope(&cone_asym);
    assert!(
        (s_orig - 2.0 / 2.01).abs() < 1e-12,
        "asymmetric cone slope must equal 2.0/2.01, got {s_orig}"
    );
    let c_top_f = find_plane_by_normal(&cone_asym, Vector3::new(0.0, 0.0, 1.0));
    let cone_off =
        offset_faces(&cone_asym, &[c_top_f], 2.0).expect("offset top of asymmetric cone");
    assert_valid_watertight(&cone_off, "asymmetric cone after outward offset");
    let s_off = cone_slope(&cone_off);
    assert!(
        (s_off - s_orig).abs() < 1e-12,
        "outward offset must preserve exact asymmetric cone slope (got {s_off}, orig {s_orig})"
    );
}

#[test]
fn distinct_nearby_round_sizes_on_same_support_are_not_coalesced() {
    // Regression (Codex P2): two opposite top-edge chamfers with nearby but distinct equal-distance
    // setbacks (100.0 and 100.0005) on a fine-tolerance body (1e-7) must remain in separate
    // regeneration groups so moving the top face preserves both exact dimensions instead of
    // coalescing them to one size.
    let tol = Tolerance::default().with_linear(1e-7).expect("1e-7 tol");
    let bx = extrude(
        &Profile::rectangle(400.0, 200.0),
        Limit::offset(100.0),
        Limit::offset(100.0),
        tol,
    )
    .expect("large box");
    let top = find_plane_by_normal(&bx, Vector3::new(0.0, 0.0, 1.0));
    let left = find_plane_by_normal(&bx, Vector3::new(-1.0, 0.0, 0.0));
    let e_left = shared_edge(&bx, top, left);
    let c1 = chamfer_edges(&bx, &[e_left], 100.0, tol)
        .expect("100.0 left chamfer")
        .body;
    let top1 = find_plane_by_normal(&c1, Vector3::new(0.0, 0.0, 1.0));
    let right1 = find_plane_by_normal(&c1, Vector3::new(1.0, 0.0, 0.0));
    let e_right = shared_edge(&c1, top1, right1);
    let c2 = chamfer_edges(&c1, &[e_right], 100.0005, tol)
        .expect("100.0005 right chamfer")
        .body;
    assert_valid_watertight(&c2, "initial dual-size chamfered box");

    let top2 = find_plane_by_normal(&c2, Vector3::new(0.0, 0.0, 1.0));
    let (moved, journal) = move_faces_journalled(&c2, &[top2], Vector3::new(0.0, 0.0, 20.0))
        .expect("move top with 100.0 and 100.0005 chamfers");
    assert!(
        journal.is_empty(),
        "dual-size chamfer lineage lost: {journal:?}"
    );
    assert_valid_watertight(&moved, "moved dual-size chamfered box");

    let top_after = find_plane_by_normal(&moved, Vector3::new(0.0, 0.0, 1.0));
    let top_face = moved
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .find(|f| f.id == top_after)
        .expect("top face after move");
    let mut x_min = f64::INFINITY;
    let mut x_max = f64::NEG_INFINITY;
    for coedge in top_face.loops.iter().flat_map(|l| &l.coedges) {
        let edge = moved.edge(coedge.edge).expect("edge");
        for vid in edge.vertices {
            let x = moved.vertex(vid).expect("vertex").point.x;
            x_min = x_min.min(x);
            x_max = x_max.max(x);
        }
    }
    assert!(
        (x_min - (-100.0)).abs() < 1e-6,
        "left 100.0 chamfer must stay exact: x_min={x_min}"
    );
    assert!(
        (x_max - 99.9995).abs() < 1e-6,
        "right 100.0005 chamfer must stay exact: x_max={x_max}"
    );
}
