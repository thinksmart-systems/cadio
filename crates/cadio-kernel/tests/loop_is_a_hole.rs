//! M0's acceptance: a face says which of its loops are holes, so a band whose two loops are both its
//! boundary is not read as a plate with a bore.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::Limit;
use cadio_kernel::boolean::cut;
use cadio_kernel::extrude_on;
use cadio_model::{
    Body, Coedge, EntityId, Face, Loop, Plane, Point3, Profile, Sense, SurfaceDef, SurfaceRef,
    Tolerance, Vector3,
};

fn plate() -> Body {
    extrude_on(
        &Profile::rectangle(20.0, 20.0),
        Plane::xy(),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("a plate")
}

/// A radius-5 cylinder about the vertical line through the origin, running `z0` to `z1`.
fn bore(z0: f64, z1: f64) -> Body {
    let middle = (z0 + z1) / 2.0;
    let half = (z1 - z0) / 2.0;
    let plane = Plane::new(
        Point3::new(0.0, 0.0, middle),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    extrude_on(
        &Profile::circle(5.0),
        plane,
        Limit::offset(half),
        Limit::offset(half),
        Tolerance::default(),
    )
    .expect("a cylinder")
}

#[test]
fn a_bored_plate_states_the_bore_and_the_bore_wall_states_no_hole() {
    let bored = cut(&plate(), &bore(-3.0, 3.0)).expect("a bore");
    let mut stated = 0;
    let mut walls = 0;
    for face in bored.shells.iter().flat_map(|shell| &shell.faces) {
        match bored.surface(face.surface) {
            Some(SurfaceDef::Plane { .. }) => {
                stated += face.loops.iter().filter(|l| l.internal).count()
            }
            Some(SurfaceDef::Cylinder { .. }) => {
                walls += 1;
                assert!(
                    face.loops.iter().all(|loop_| !loop_.internal),
                    "a bore's wall is a band: its loops are both boundary, so neither is a hole"
                );
                assert!(!face.states_holes(), "and the wall says it states none");
            }
            _ => {}
        }
    }
    assert!(
        stated >= 1,
        "the plate states the bore as a hole; it stated {stated}"
    );
    assert!(walls >= 1, "the bore's wall is a cylindrical band");
}

#[test]
fn both_hole_rims_wind_clockwise_as_seen_from_their_outward_cap_normal() {
    let bored =
        cadio_kernel::cut_through_hole(&plate(), cadio_kernel::Hole::at(0.0, 0.0, 3.0)).unwrap();
    assert_inner_winding(&bored);
    assert_inner_winding(&cut(&plate(), &bore(-3., 3.)).unwrap());
}

fn assert_inner_winding(bored: &Body) {
    let mut rims = 0;
    for cap in &bored.shells[0].faces {
        let Some(SurfaceDef::Plane { normal, .. }) = bored.surface(cap.surface) else {
            continue;
        };
        for ring in cap.loops.iter().filter(|ring| ring.internal) {
            let coedge = &ring.coedges[0];
            let edge = bored.edge(coedge.edge).expect("cap edge");
            let curve = bored.curve(edge.curve).expect("rim curve");
            let a = curve.point_at(0.0);
            let b = curve.point_at(0.25);
            let c = curve.point_at(0.5);
            let orientation = if coedge.sense == cap.sense { 1.0 } else { -1.0 };
            assert!(
                orientation * (b - a).cross(c - a).dot(*normal) < 0.0,
                "hole rim winds outward on cap {:?}",
                cap.id
            );
            rims += 1;
        }
    }
    assert_eq!(rims, 2);
}

fn one_loop(edge: u64, internal: bool) -> Loop {
    Loop {
        coedges: vec![Coedge {
            pcurve: None,
            edge: EntityId::new(edge),
            sense: Sense::Forward,
        }],
        split: None,
        internal,
    }
}

fn face_with(loops: Vec<Loop>) -> Face {
    Face {
        id: EntityId::new(1),
        surface: SurfaceRef(0),
        sense: Sense::Forward,
        loops,
        domain: None,
        tolerance: cadio_model::Tolerance::default(),
    }
}

#[test]
fn the_outer_loop_is_the_one_that_is_not_a_hole_even_when_it_is_written_second() {
    let face = face_with(vec![one_loop(10, true), one_loop(11, false)]);
    assert!(face.states_holes());
    let outer = face.outer_loop().expect("a face has a boundary");
    assert_eq!(
        outer.coedges[0].edge,
        EntityId::new(11),
        "the boundary is the loop the face says bounds it, not the first one written"
    );
}

#[test]
fn a_band_states_no_hole_even_though_it_has_two_loops() {
    let band = face_with(vec![one_loop(20, false), one_loop(21, false)]);
    assert!(
        !band.states_holes(),
        "a band has two boundary loops and no holes"
    );
    assert_eq!(
        band.loops.iter().filter(|loop_| loop_.internal).count(),
        0,
        "reading loop order as holes would invent one on every band"
    );
}
