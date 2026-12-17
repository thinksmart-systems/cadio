//! Every face states the box it was built over, and the points on its own loops stand inside it.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::nurbs_intersect::{Analytic, Bounded};
use cadio_kernel::{Limit, extrude, revolve};
use cadio_model::{Axis, Body, Plane, Point3, Profile, Tolerance, Vector3};

/// The box a face states contains every vertex of its own loops, in the surface's own parameters.
fn loops_stand_inside(body: &Body) -> usize {
    let mut checked = 0;
    for shell in &body.shells {
        for face in &shell.faces {
            let Some(surface) = body.surface(face.surface) else {
                continue;
            };
            let domain = face
                .domain
                .expect("the face states the box it was built over");
            let bounded = Analytic { surface, domain };
            for coedge in face.loops.iter().flat_map(|loop_| &loop_.coedges) {
                let Some(edge) = body.edge(coedge.edge) else {
                    continue;
                };
                for vertex in edge.vertices {
                    let Some(vertex) = body.vertex(vertex) else {
                        continue;
                    };
                    let (u, v) = bounded.invert(vertex.point, 1e-6).unwrap_or_else(|| {
                        panic!("a loop vertex left its face's box: {:?}", vertex.point)
                    });
                    assert!(
                        u >= domain.u0 - 1e-9
                            && u <= domain.u1 + 1e-9
                            && v >= domain.v0 - 1e-9
                            && v <= domain.v1 + 1e-9,
                        "({u}, {v}) outside {:?}",
                        domain
                    );
                    checked += 1;
                }
            }
        }
    }
    checked
}

#[test]
fn an_extrusions_faces_state_the_box_each_was_built_over() {
    let profile = Profile::rectangle(4.0, 3.0);
    let body = extrude(
        &profile,
        Limit::offset(1.0),
        Limit::offset(1.0),
        Tolerance::default(),
    )
    .expect("a box");
    let checked = loops_stand_inside(&body);
    eprintln!("{checked} loop vertices stand inside their own face's box");
    assert_eq!(checked, 48, "six faces, four edges each, two ends each");

    // The caps are the rectangle: four by three, in the plane's own frame.
    let caps: Vec<_> = body.shells[0]
        .faces
        .iter()
        .filter_map(|face| face.domain)
        // The cap's own frame comes from its normal, so the rectangle's sides may swap between the
        // two caps: what is fixed is that the pair is four and three.
        .filter(|domain| {
            let (u, v) = (domain.u1 - domain.u0, domain.v1 - domain.v0);
            ((u - 4.0).abs() < 1e-9 && (v - 3.0).abs() < 1e-9)
                || ((u - 3.0).abs() < 1e-9 && (v - 4.0).abs() < 1e-9)
        })
        .collect();
    assert_eq!(caps.len(), 2, "two caps of four by three");
}

#[test]
fn a_round_extrusion_states_the_cylinder_and_its_whole_turn() {
    let profile = Profile::circle(2.0);
    let body = extrude(
        &profile,
        Limit::offset(2.5),
        Limit::offset(2.5),
        Tolerance::default(),
    )
    .expect("a cylinder");
    let domains: Vec<_> = body.shells[0]
        .faces
        .iter()
        .filter_map(|face| face.domain)
        .collect();
    let wall = domains
        .iter()
        .find(|domain| (domain.u1 - domain.u0 - std::f64::consts::TAU).abs() < 1e-9)
        .expect("the wall states one whole turn");
    assert!((wall.v1 - wall.v0 - 5.0).abs() < 1e-9, "{wall:?}");
    assert!(loops_stand_inside(&body) > 0);
}

/// A tube revolved from a 1 × 2 rectangle about Z: two annuli and one wall, every face stating its box,
/// and the wall stating one whole turn.
#[test]
fn a_revolutions_faces_state_the_box_each_was_built_over() {
    // The axis runs through the profile plane's own origin, which is where a revolve requires it:
    // the profile is a band one to two out, two deep.
    let profile = Profile::polyline(&[
        cadio_model::Point2::new(1.0, 0.0),
        cadio_model::Point2::new(2.0, 0.0),
        cadio_model::Point2::new(2.0, 2.0),
        cadio_model::Point2::new(1.0, 2.0),
    ])
    .expect("a band");
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let body = revolve(&profile, plane, Axis::Z, Tolerance::default()).expect("a tube");
    assert!(
        loops_stand_inside(&body) > 0,
        "every loop stands in its own box"
    );
    let domains: Vec<_> = body.shells[0]
        .faces
        .iter()
        .filter_map(|face| face.domain)
        .collect();
    assert_eq!(
        domains.len(),
        body.shells[0].faces.len(),
        "every face states one"
    );
    assert!(
        domains
            .iter()
            .any(|domain| (domain.u1 - domain.u0 - std::f64::consts::TAU).abs() < 1e-6),
        "the wall is one whole turn: {domains:?}"
    );
}

#[test]
fn both_caps_include_arc_extrema_in_the_surface_frame() {
    use cadio_model::{Point2, Segment, SurfaceDef};
    let a = Point2::new(5., 1.);
    let b = Point2::new(-1., 1.);
    let profile = Profile::from_segments(vec![
        Segment::arc_through(a, Point2::new(2., 4.), b).expect("upper"),
        Segment::arc_through(b, Point2::new(2., -2.), a).expect("lower"),
    ]);
    for x in [Vector3::new(1., 0., 0.), Vector3::new(3., 4., 0.)] {
        let plane = Plane::new(Point3::new(1., 2., 3.), Vector3::new(0., 0., 1.), x);
        let body = cadio_kernel::extrude_on(
            &profile,
            plane,
            Limit::offset(2.),
            Limit::offset(5.),
            Tolerance::default(),
        )
        .expect("split disk");
        let mut caps = 0;
        for face in &body.shells[0].faces {
            if matches!(body.surface(face.surface), Some(SurfaceDef::Plane { .. })) {
                let d = face.domain.expect("cap domain");
                assert!((d.u1 - d.u0 - 6.).abs() < 1e-9, "{d:?}");
                assert!((d.v1 - d.v0 - 6.).abs() < 1e-9, "{d:?}");
                caps += 1;
            }
        }
        assert_eq!(caps, 2);
    }
}
