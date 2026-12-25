//! K0: the same input produces the same topology, in the same order, byte for byte.
//!
//! Each construction is built twice and the two bodies are compared field by field:
//! every entity id in order, every geometric or topological value, the shell / face /
//! loop / coedge / edge / vertex counts, and the mass properties. No serialised form
//! is involved; the comparison walks the in-memory structures.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::capability::{BooleanOperation, Limit};
use cadio_kernel::fillet::{fillet_vertical_edges, vertical_edges};
use cadio_kernel::{
    Hole, Rod, cut, cut_through_hole, extrude, extrude_on, mass, revolve, union_through_rod,
};
use cadio_model::{Axis, Body, Plane, Point2, Point3, Profile, Segment, Tolerance, Turn, Vector3};

#[derive(Debug, PartialEq, Eq)]
struct Counts {
    shells: usize,
    faces: usize,
    loops: usize,
    coedges: usize,
    edges: usize,
    vertices: usize,
    surfaces: usize,
    curves: usize,
}

fn counts(body: &Body) -> Counts {
    let mut loops = 0;
    let mut coedges = 0;
    for shell in &body.shells {
        for face in &shell.faces {
            loops += face.loops.len();
            coedges += face
                .loops
                .iter()
                .map(|loop_| loop_.coedges.len())
                .sum::<usize>();
        }
    }
    Counts {
        shells: body.shells.len(),
        faces: body.face_count(),
        loops,
        coedges,
        edges: body.edges.len(),
        vertices: body.vertices.len(),
        surfaces: body.surfaces.len(),
        curves: body.curves.len(),
    }
}

fn assert_same_topology(name: &str, left: &Body, right: &Body) {
    assert_eq!(counts(left), counts(right), "{name}: counts differ");
    assert!(
        left.face_count() > 0,
        "{name}: a body with no face proves nothing"
    );
    assert_eq!(left.id, right.id, "{name}: body id");
    assert_eq!(left.sweep, right.sweep, "{name}: sweep");
    assert_eq!(left.tolerance, right.tolerance, "{name}: tolerance");

    // Definitions first, in their own order.
    assert_eq!(left.surfaces, right.surfaces, "{name}: surfaces");
    assert_eq!(left.curves, right.curves, "{name}: curves");

    // Vertices and edges: ids, geometric values, and the order they were created in.
    assert_eq!(
        left.vertices.len(),
        right.vertices.len(),
        "{name}: vertices"
    );
    for (index, (one, other)) in left.vertices.iter().zip(&right.vertices).enumerate() {
        assert_eq!(one.id, other.id, "{name}: vertex {index} id");
        assert_eq!(one.point, other.point, "{name}: vertex {index} point");
    }
    assert_eq!(left.edges.len(), right.edges.len(), "{name}: edges");
    for (index, (one, other)) in left.edges.iter().zip(&right.edges).enumerate() {
        assert_eq!(one.id, other.id, "{name}: edge {index} id");
        assert_eq!(one.curve, other.curve, "{name}: edge {index} curve");
        assert_eq!(
            one.vertices, other.vertices,
            "{name}: edge {index} vertices"
        );
    }

    // Shells, faces, loops and coedges, in the order the builder emitted them.
    assert_eq!(left.shells.len(), right.shells.len(), "{name}: shells");
    for (shell_index, (one, other)) in left.shells.iter().zip(&right.shells).enumerate() {
        assert_eq!(
            one.faces.len(),
            other.faces.len(),
            "{name}: shell {shell_index} faces"
        );
        for (face_index, (face, other_face)) in one.faces.iter().zip(&other.faces).enumerate() {
            assert_eq!(
                face.id, other_face.id,
                "{name}: shell {shell_index} face {face_index} id"
            );
            assert_eq!(
                face.surface, other_face.surface,
                "{name}: shell {shell_index} face {face_index} surface"
            );
            assert_eq!(
                face.sense, other_face.sense,
                "{name}: shell {shell_index} face {face_index} sense"
            );
            assert_eq!(
                face.loops.len(),
                other_face.loops.len(),
                "{name}: shell {shell_index} face {face_index} loops"
            );
            for (loop_index, (loop_, other_loop)) in
                face.loops.iter().zip(&other_face.loops).enumerate()
            {
                assert_eq!(
                    loop_.coedges.len(),
                    other_loop.coedges.len(),
                    "{name}: shell {shell_index} face {face_index} loop {loop_index} coedges"
                );
                for (coedge_index, (coedge, other_coedge)) in
                    loop_.coedges.iter().zip(&other_loop.coedges).enumerate()
                {
                    assert_eq!(
                        coedge.edge, other_coedge.edge,
                        "{name}: shell {shell_index} face {face_index} loop {loop_index} \
                         coedge {coedge_index} edge"
                    );
                    assert_eq!(
                        coedge.sense, other_coedge.sense,
                        "{name}: shell {shell_index} face {face_index} loop {loop_index} \
                         coedge {coedge_index} sense"
                    );
                }
            }
        }
    }

    let volume = (mass::volume(left), mass::volume(right));
    assert_eq!(
        volume.0.to_bits(),
        volume.1.to_bits(),
        "{name}: volume {} against {}",
        volume.0,
        volume.1
    );
    let area = (mass::area(left), mass::area(right));
    assert_eq!(
        area.0.to_bits(),
        area.1.to_bits(),
        "{name}: area {} against {}",
        area.0,
        area.1
    );
}

fn polygon(points: &[(f64, f64)]) -> Profile {
    let segments = (0..points.len())
        .map(|index| {
            let (from, to) = (points[index], points[(index + 1) % points.len()]);
            Segment::Line {
                from: Point2::new(from.0, from.1),
                to: Point2::new(to.0, to.1),
            }
        })
        .collect();
    Profile::from_segments(segments)
}

fn rectangle_at(x: f64, y: f64, width: f64, height: f64) -> Profile {
    let (w, h) = (width * 0.5, height * 0.5);
    let points = [
        (x - w, y - h),
        (x + w, y - h),
        (x + w, y + h),
        (x - w, y + h),
    ];
    polygon(&points)
}

fn boxed() -> Body {
    extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a box")
}

fn cylinder() -> Body {
    extrude(
        &Profile::circle(2.0),
        Limit::offset(3.0),
        Limit::offset(3.0),
        Tolerance::default(),
    )
    .expect("a cylinder")
}

fn slot() -> Body {
    extrude(
        &Profile::slot(10.0, 4.0),
        Limit::offset(3.0),
        Limit::offset(3.0),
        Tolerance::default(),
    )
    .expect("a slot")
}

fn profile_extrude() -> Body {
    // An L: six lines, so the loop order is observable in the edges and vertices.
    let l = polygon(&[
        (0.0, 0.0),
        (20.0, 0.0),
        (20.0, 6.0),
        (6.0, 6.0),
        (6.0, 12.0),
        (0.0, 12.0),
    ]);
    extrude(
        &l,
        Limit::offset(3.0),
        Limit::offset(4.0),
        Tolerance::default(),
    )
    .expect("an L-shaped prism")
}

fn plate_with_a_hole() -> Body {
    let outer = Profile::rectangle(20.0, 10.0);
    let start = Point2::new(1.0, 0.0);
    let hole = vec![Segment::Arc {
        centre: Point2::new(0.0, 0.0),
        radius: 1.0,
        from: start,
        to: start,
        turn: Turn::Cw,
    }];
    let profile = Profile::from_loops(vec![outer.segments().to_vec(), hole]);
    extrude(
        &profile,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a plate with a hole")
}

fn profile_on_a_tilted_plane() -> Body {
    let plane = Plane::new(
        Point3::new(1.0, 2.0, 3.0),
        Vector3::new(1.0, 1.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
    );
    extrude_on(
        &Profile::slot(10.0, 4.0),
        plane,
        Limit::offset(2.0),
        Limit::offset(3.0),
        Tolerance::default(),
    )
    .expect("a slot on a tilted plane")
}

fn revolve_a_ring() -> Body {
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, -1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let profile = polygon(&[(1.0, 0.0), (3.0, 0.0), (3.0, 4.0), (1.0, 4.0)]);
    revolve(&profile, plane, Axis::Z, Tolerance::default()).expect("a revolved ring")
}

fn a_hole_through_a_box() -> Body {
    cut_through_hole(&boxed(), Hole::at(0.0, 0.0, 2.0)).expect("a hole")
}

fn a_rod_through_a_box() -> Body {
    union_through_rod(&boxed(), Rod::new(Hole::at(0.0, 0.0, 2.0), -10.0, 10.0)).expect("a rod")
}

fn a_cylinder_through_a_plate() -> Body {
    // The tool is a body, and the hole's rims come from its surface's intersection with
    // the plate's caps rather than from an outline.
    let tool = extrude(
        &Profile::circle(2.0),
        Limit::offset(7.0),
        Limit::offset(7.0),
        Tolerance::default(),
    )
    .expect("a cylindrical tool");
    cut(&boxed(), &tool).expect("a hole from the intersection")
}

fn combine_profiles(operation: BooleanOperation) -> Body {
    let a = Profile::rectangle(4.0, 2.0);
    let b = rectangle_at(0.5, 0.5, 2.0, 2.0);
    let combined = cadio_kernel::combine_profiles(&a, &b, operation, Tolerance::default())
        .expect("two crossing outlines combine");
    extrude(
        &combined,
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("the combined outline extrudes")
}

fn filleted_box() -> Body {
    let body = boxed();
    let edges = vertical_edges(&body);
    assert_eq!(edges.len(), 4, "a box has four vertical edges");
    fillet_vertical_edges(&body, &edges, 2.0).expect("the four edges fillet")
}

fn solid_boolean_union() -> Body {
    let a = boxed();
    let b = extrude_on(
        &Profile::rectangle(10.0, 10.0),
        Plane::new(
            Point3::new(5.0, 3.0, 2.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("second box");
    cadio_kernel::solid_boolean::combine_bodies(
        &a,
        &b,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("solid union")
}

fn combine_cylinder_boss() -> Body {
    let plate = extrude(
        &Profile::rectangle(20.0, 20.0),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("plate");
    let boss = extrude_on(
        &Profile::circle(4.0),
        Plane::new(
            Point3::new(0.0, 0.0, 2.5),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(2.5),
        Limit::offset(2.5),
        Tolerance::default(),
    )
    .expect("boss cylinder");
    cadio_kernel::boolean::combine_cylinder(
        &plate,
        &boss,
        BooleanOperation::Union,
        Tolerance::default(),
    )
    .expect("boss on plate")
}

fn oblique_cut_plate() -> Body {
    let plate = extrude(
        &Profile::rectangle(20.0, 20.0),
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("plate");
    let (dx, dz) = 45.0_f64.to_radians().sin_cos();
    let drill = extrude_on(
        &Profile::circle(2.0),
        Plane::new(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(dx, 0.0, dz),
            Vector3::new(0.0, 1.0, 0.0),
        ),
        Limit::offset(10.0),
        Limit::offset(10.0),
        Tolerance::default(),
    )
    .expect("oblique drill");
    cut(&plate, &drill).expect("oblique cut")
}

type BuildCase = (&'static str, fn() -> Body);

#[test]
fn the_same_input_builds_the_same_topology_in_the_same_order() {
    let cases: [BuildCase; 17] = [
        ("box", boxed),
        ("cylinder", cylinder),
        ("slot", slot),
        ("profile extrude", profile_extrude),
        ("profile with a hole", plate_with_a_hole),
        ("profile on a tilted plane", profile_on_a_tilted_plane),
        ("revolve", revolve_a_ring),
        ("boolean union", || {
            combine_profiles(BooleanOperation::Union)
        }),
        ("boolean removal", || {
            combine_profiles(BooleanOperation::Removal)
        }),
        ("boolean intersection", || {
            combine_profiles(BooleanOperation::Intersection)
        }),
        ("cut through hole", a_hole_through_a_box),
        ("rod through box", a_rod_through_a_box),
        ("cylinder through a plate", a_cylinder_through_a_plate),
        ("fillet", filleted_box),
        ("solid boolean union", solid_boolean_union),
        ("combine cylinder boss", combine_cylinder_boss),
        ("oblique cut plate", oblique_cut_plate),
    ];

    for (name, build) in cases {
        let first = build();
        let second = build();
        assert_same_topology(name, &first, &second);
    }
}
