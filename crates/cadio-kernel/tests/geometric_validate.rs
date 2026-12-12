//! The checks that are about where the geometry is, not only how the graph is wired.

use cadio_kernel::Limit;
use cadio_kernel::extrude::extrude_on;
use cadio_kernel::validate::{ValidationError, distance_to_curve, validate};
use cadio_model::{Plane, Point3, Profile, Sense, Tolerance, Vector3};

fn box_body() -> cadio_model::Body {
    extrude_on(
        &Profile::rectangle(20.0, 10.0),
        Plane::xy(),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("a box")
}

#[test]
fn a_box_the_kernel_built_passes() {
    validate(&box_body()).expect("a box is valid");
}

#[test]
fn rejects_euler_counts_above_the_closed_shell_limit_or_of_wrong_parity() {
    let mut extra_vertices = box_body();
    // Two unused vertices keep parity even but make the implied genus negative.
    for id in [9000, 9001] {
        let mut orphan = extra_vertices.vertices[0].clone();
        orphan.id = cadio_model::EntityId::new(id);
        extra_vertices.vertices.push(orphan);
    }
    assert_eq!(validate(&extra_vertices), Err(ValidationError::Euler));

    let mut extra_edge = box_body();
    let mut orphan = extra_edge.edges[0].clone();
    orphan.id = cadio_model::EntityId::new(9000);
    extra_edge.edges.push(orphan);
    assert_eq!(validate(&extra_edge), Err(ValidationError::Euler));
}

#[test]
fn a_square_hole_keeps_the_shell_euler_characteristic() {
    use cadio_kernel::{extrude, mass};
    use cadio_model::{Point2, Segment};
    let line = |a: (f64, f64), b: (f64, f64)| Segment::Line {
        from: Point2::new(a.0, a.1),
        to: Point2::new(b.0, b.1),
    };
    // a hole is written clockwise: right, down, left, up
    let hole = vec![
        line((2.0, 2.0), (2.0, 4.0)),
        line((2.0, 4.0), (4.0, 4.0)),
        line((4.0, 4.0), (4.0, 2.0)),
        line((4.0, 2.0), (2.0, 2.0)),
    ];
    let mut loops = vec![Profile::rectangle(20.0, 10.0).segments().to_vec()];
    loops.push(hole);
    let profile = Profile::from_loops(loops);
    let body = extrude(
        &profile,
        Limit::offset(1.0),
        Limit::offset(1.0),
        Tolerance::default(),
    )
    .expect("a plate with a square hole extrudes");
    validate(&body).expect("genus one passes the Euler check");
    let area = 200.0 - 4.0;
    assert!((mass::volume(&body) - area * 2.0).abs() < 1e-9);
    assert_eq!(body.face_count(), 10);
}

#[test]
fn each_disconnected_solid_contributes_one_shell_to_the_euler_count() {
    use cadio_kernel::capability::BooleanOperation;
    use cadio_kernel::solid_boolean::combine_bodies;

    let left = box_body();
    let right = left.translated([100.0, 0.0, 0.0]);
    let union = combine_bodies(&left, &right, BooleanOperation::Union, Tolerance::default())
        .expect("disjoint boxes produce separate shells");
    assert_eq!(union.shells.len(), 2);
    assert_eq!(validate(&union), Ok(()));
}

#[test]
fn closed_shell_requires_volume_relative_to_its_cubed_extent() {
    let profile = Profile::rectangle(1000.0, 0.001);
    let mut plate = extrude_on(
        &profile,
        Plane::xy(),
        Limit::offset(0.005),
        Limit::offset(0.005),
        Tolerance::default(),
    )
    .expect("0.01 volume is sufficient at this extent");
    assert_eq!(validate(&plate), Ok(()));

    // Compress the axis-aligned plate to volume 0.0005, below the roughly 0.001 limit.
    let flatten = |point: Point3| Point3::new(point.x, point.y, point.z / 20.0);
    plate.sweep = None;
    for vertex in &mut plate.vertices {
        vertex.point = flatten(vertex.point);
    }
    for curve in &mut plate.curves {
        *curve =
            cadio_model::CurveDef::line(flatten(curve.point_at(0.0)), flatten(curve.point_at(1.0)));
    }
    for surface in &mut plate.surfaces {
        let cadio_model::SurfaceDef::Plane { origin, .. } = surface else {
            panic!("the plate has only planar faces");
        };
        *origin = flatten(*origin);
    }
    for face in plate.shells.iter_mut().flat_map(|shell| &mut shell.faces) {
        for coedge in face.loops.iter_mut().flat_map(|ring| &mut ring.coedges) {
            coedge.pcurve = None;
        }
    }
    cadio_kernel::pcurve::fill_pcurves(&mut plate);
    assert_eq!(validate(&plate), Err(ValidationError::PositiveVolume));
}

#[test]
fn two_distinct_vertices_on_one_point_are_a_degenerate_edge() {
    let mut body = box_body();
    let [first, second] = [body.vertices[0].id, body.vertices[1].id];
    assert_ne!(first, second, "two vertices to collapse");
    let point = body.vertices[0].point;
    body.vertices[1].point = point;
    assert_eq!(
        validate(&body),
        Err(ValidationError::DegenerateEdge),
        "an edge of no length is not a boundary"
    );
}

#[test]
fn a_closed_edge_is_still_allowed_to_end_where_it_starts() {
    // A circle is one vertex used twice — the degenerate-edge check must not confuse that with an
    // edge whose two vertices are different and coincide.
    let mut body = box_body();
    let edge = &mut body.edges[0];
    edge.vertices[1] = edge.vertices[0];
    let _ = Sense::Forward;
    // The edge-use count still holds (the loop closes through one vertex), so the refusal, if any, is
    // the degenerate one — and it must not be.
    if let Err(ValidationError::DegenerateEdge) = validate(&body) {
        panic!("a closed edge is not degenerate");
    }
}

#[test]
fn a_vertex_that_has_drifted_off_its_edge_is_refused() {
    // Topology alone cannot see this: the loop still closes, every edge is used twice, and the Euler
    // characteristic still holds. The corner has simply stopped standing on the curve that runs through it.
    let mut body = box_body();
    let vertex = body.edges[0].vertices[0];
    let index = body
        .vertices
        .iter()
        .position(|candidate| candidate.id == vertex)
        .expect("the vertex");
    let original = body.vertices[index].point;
    let drifted = Point3::new(original.x + 1.0, original.y + 1.0, original.z);
    for _ in 0..2 {
        body.vertices[index].point = drifted;
        assert_eq!(validate(&body), Err(ValidationError::VertexOffCurve));
        body.vertices[index].point = original;
        validate(&body).expect("restoring the vertex restores valid geometry");
    }
}

#[test]
fn a_long_edge_does_not_get_a_longer_leash() {
    // A thousand-millimetre edge is checked as finely as a ten-millimetre one: the distance is closed form for a
    // line, so there is no sampling resolution to hide behind — half a millimetre off is refused.
    let mut body = {
        use cadio_kernel::Limit;
        use cadio_kernel::extrude::extrude_on;
        extrude_on(
            &cadio_model::Profile::rectangle(1000.0, 10.0),
            cadio_model::Plane::xy(),
            Limit::offset(5.0),
            Limit::offset(5.0),
            Tolerance::default(),
        )
        .expect("a long plate")
    };
    let vertex = body.edges[0].vertices[0];
    let found = body
        .vertices
        .iter_mut()
        .find(|candidate| candidate.id == vertex)
        .expect("the vertex");
    found.point = Point3::new(found.point.x, found.point.y + 0.5, found.point.z);
    assert_eq!(
        validate(&body),
        Err(ValidationError::VertexOffCurve),
        "half a millimetre off a metre-long edge is still off it"
    );
}

#[test]
fn an_edge_curve_that_leaves_a_faces_plane_is_refused() {
    // The loop still closes, every edge is used twice and every vertex stands on its own curve: what is wrong is
    // that the curve the face is bounded by is not in the face.
    let mut body = box_body();
    let edge = body.edges[0].id;
    let curve = body.edges[0].curve.0;
    let origin = body.vertices[0].point;
    body.curves[curve] = cadio_model::CurveDef::Circle {
        centre: origin,
        normal: cadio_model::Vector3::new(1.0, 0.0, 0.0),
        radius: 1.0,
        start: 0.0,
        span: std::f64::consts::TAU,
    };
    let _ = edge;
    assert_eq!(
        validate(&body),
        Err(ValidationError::CurveOffSurface),
        "a circle standing on its edge is not a boundary of a face in the z = -5 plane"
    );
}

/// A body carrying one curve between two corners, closed by the straight chord back: the smallest shape that can
/// ask a question about one curve.
fn carrier(
    surface: cadio_model::SurfaceDef,
    curve: cadio_model::CurveDef,
    a: Point3,
    b: Point3,
) -> cadio_model::Body {
    use cadio_model::{
        Body, Coedge, CurveRef, Edge, EntityId, Face, Loop, Sense, Shell, SurfaceRef, Vector3,
        Vertex,
    };
    let chord = cadio_model::CurveDef::Line {
        origin: b,
        direction: (Vector3::from(a) - Vector3::from(b))
            .normalized()
            .unwrap_or(Vector3::new(1.0, 0.0, 0.0)),
        length: a.distance(b),
    };
    let loop_with = |sense: Sense| Loop {
        coedges: vec![
            Coedge {
                pcurve: None,
                edge: EntityId::new(3),
                sense,
            },
            Coedge {
                pcurve: None,
                edge: EntityId::new(4),
                sense,
            },
        ],
        split: None,
        internal: false,
    };
    Body {
        kind: cadio_model::BodyKind::Solid,
        id: EntityId::new(1),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    id: EntityId::new(5),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![loop_with(Sense::Forward)],
                    domain: None,
                    tolerance: cadio_model::Tolerance::default(),
                },
                Face {
                    id: EntityId::new(6),
                    surface: SurfaceRef(0),
                    sense: Sense::Reversed,
                    loops: vec![loop_with(Sense::Reversed)],
                    domain: None,
                    tolerance: cadio_model::Tolerance::default(),
                },
            ],
        }],
        edges: vec![
            Edge {
                id: EntityId::new(3),
                curve: CurveRef(0),
                vertices: [EntityId::new(7), EntityId::new(8)],
                tolerance: cadio_model::Tolerance::default(),
            },
            Edge {
                id: EntityId::new(4),
                curve: CurveRef(1),
                vertices: [EntityId::new(8), EntityId::new(7)],
                tolerance: cadio_model::Tolerance::default(),
            },
        ],
        vertices: vec![
            Vertex {
                id: EntityId::new(7),
                point: a,
                tolerance: cadio_model::Tolerance::default(),
            },
            Vertex {
                id: EntityId::new(8),
                point: b,
                tolerance: cadio_model::Tolerance::default(),
            },
        ],
        surfaces: vec![surface],
        curves: vec![curve, chord],
        tolerance: Tolerance::default(),
    }
}

fn circle_from(start: f64, span: f64) -> cadio_model::CurveDef {
    cadio_model::CurveDef::Circle {
        centre: Point3::new(0.0, 0.0, 0.0),
        normal: cadio_model::Vector3::new(0.0, 0.0, 1.0),
        radius: 1.0,
        start,
        span,
    }
}

#[test]
fn arc_distance_uses_the_angular_tolerance_only_near_the_swept_end() {
    let centre = Point3::new(0.0, 0.0, 0.0);
    let axis = Vector3::new(0.0, 0.0, 1.0);
    // At this radius the angular tolerance is much larger than floating-point coordinate noise.
    let radius = 1e10;
    let circle = cadio_model::CurveDef::circle(centre, axis, radius);
    let point_at_angle = |angle| circle.point_at(angle / std::f64::consts::TAU);
    let start = 0.7;
    for span in [1.0_f64, -1.0, 0.0] {
        let arc = cadio_model::CurveDef::arc(centre, axis, radius, start, span);
        let just_inside = point_at_angle(start + span + 0.5e-12_f64.copysign(span));
        assert!(distance_to_curve(&arc, just_inside) < 1e-5, "span {span}");

        let just_outside = point_at_angle(start + span + 2e-12_f64.copysign(span));
        let end_distance = just_outside.distance(arc.point_at(1.0));
        assert!(end_distance > 0.01);
        assert!(
            (distance_to_curve(&arc, just_outside) - end_distance).abs() < 1e-5,
            "span {span}"
        );
    }
}

#[test]
fn a_vertex_off_a_circles_plane_is_off_the_circle_however_well_its_radius_matches() {
    // (0.8, 0, 0.6) stands exactly one unit from the centre — on the *sphere* the old check measured — and six
    // tenths off the circle's plane. The curve is a boundary of a cylindrical face here, so the plane check does
    // not answer first.
    let body = carrier(
        cadio_model::SurfaceDef::Cylinder {
            origin: Point3::new(0.0, 0.0, 0.0),
            axis: cadio_model::Vector3::new(0.0, 0.0, 1.0),
            radius: 1.0,
        },
        circle_from(0.0, std::f64::consts::TAU),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(0.8, 0.0, 0.6),
    );
    assert_eq!(
        validate(&body),
        Err(ValidationError::VertexOffCurve),
        "on the sphere is not on the circle"
    );
}

#[test]
fn a_vertex_outside_an_open_arcs_sweep_is_off_the_arc() {
    // A quarter arc from angle 0 to angle 90°, with its far corner at 180°: the nearest point of the arc is one of
    // its ends, half a diameter away.
    let body = carrier(
        cadio_model::SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: cadio_model::Vector3::new(0.0, 0.0, 1.0),
        },
        circle_from(0.0, std::f64::consts::FRAC_PI_2),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(-1.0, 0.0, 0.0),
    );
    assert_eq!(
        validate(&body),
        Err(ValidationError::VertexOffCurve),
        "the arc does not reach the far corner"
    );
}

#[test]
fn a_clockwise_arc_reaches_the_vertices_its_own_way_round() {
    // The same quarter arc, swept the other way: 45° below the axis is *on* the arc, and a check that only counts
    // anticlockwise would call it 315° away.
    // The corners come from the curve's own parameterisation: a clockwise arc's 45° is not the world's 45°, and
    // a test that assumed it would be testing the basis rather than the sweep.
    let curve = circle_from(0.0, -std::f64::consts::FRAC_PI_2);
    let (start_point, middle) = (curve.point_at(0.0), curve.point_at(0.5));
    let body = carrier(
        cadio_model::SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: cadio_model::Vector3::new(0.0, 0.0, 1.0),
        },
        curve,
        start_point,
        middle,
    );
    assert_ne!(
        validate(&body),
        Err(ValidationError::VertexOffCurve),
        "a clockwise arc passes through -45°, so its corner stands on it"
    );
}

#[test]
fn an_inside_out_body_closes_and_weighs_less_than_nothing() {
    // Every face turned inside out: the shell still closes, every edge is still used once each way, and the mesh
    // encloses -2000 on a 20 x 10 x 10 box. The edge-use rule cannot see this, because it counts coedges and not
    // the faces they bound.
    let mut body = box_body();
    for shell in &mut body.shells {
        for face in &mut shell.faces {
            face.sense = face.sense.flipped();
        }
    }
    assert_eq!(
        validate(&body),
        Err(ValidationError::PositiveVolume),
        "an inside-out box bounds nothing, and it closes perfectly"
    );
}

#[test]
fn an_ellipse_is_measured_in_the_plane_it_stands_in() {
    // An ellipse standing in the XZ plane (its normal is +y): every point of it has y = 0, and its own z varies.
    // A distance measured in x and y alone would call a point five out of the plane a point on the curve.
    let ellipse = cadio_model::CurveDef::Ellipse {
        centre: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(0.0, 1.0, 0.0),
        x_axis: Vector3::new(1.0, 0.0, 0.0),
        major: 2.0,
        minor: 1.0,
        start: 0.0,
        span: std::f64::consts::TAU,
    };
    assert!(
        distance_to_curve(&ellipse, Point3::new(2.0, 0.0, 0.0)) < 1e-9,
        "the major vertex is on the ellipse"
    );

    // The truth is the distance to the nearest sample; the closed form has to agree with it in three dimensions.
    // A point in the ellipse's own plane, five along its z, is one the x/y reading calls 1.61 and the plane calls
    // 4.33 — which is the defect this judge exists for.
    let sampled = |point: Point3| {
        (0..20_000)
            .map(|step| {
                let angle = step as f64 / 20_000.0 * std::f64::consts::TAU;
                ellipse
                    .point_at(angle / std::f64::consts::TAU)
                    .distance(point)
            })
            .fold(f64::MAX, f64::min)
    };
    let in_plane = Point3::new(2.0, 0.0, 5.0);
    let closed = distance_to_curve(&ellipse, in_plane);
    let truth = sampled(in_plane);
    assert!(
        // 0.1 is the ellipse arm's own parametric approximation, not slack for a dropped axis: the defect this
        // judge was written for read 1.61 where the truth is 4.25.
        (closed - truth).abs() < 0.1,
        "the distance to {in_plane:?} is {truth} by sampling and {closed} by the closed form"
    );

    // And a point purely out of the plane is at least that far from a curve that lies in it.
    let out = distance_to_curve(&ellipse, Point3::new(0.0, 5.0, 0.0));
    assert!(
        out >= 5.0 - 1e-9,
        "a point five out of the plane reads {out}"
    );
}

#[test]
fn a_box_far_from_the_origin_still_encloses_its_own_volume() {
    // A 1 mm cube sitting at x = 1e5: its volume is 1, and `PositiveVolume` must judge it by its own extent rather
    // than by how far the part happens to sit from the world origin.
    let body = extrude_on(
        &Profile::rectangle(1.0, 1.0),
        Plane::new(
            Point3::new(100_000.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(1.0),
        Limit::offset(1.0),
        Tolerance::default(),
    )
    .expect("a box");
    assert!(
        validate(&body).is_ok(),
        "a box that encloses 1 is not judged by its distance from the origin: {:?}",
        validate(&body)
    );
}

#[test]
fn a_loop_whose_edges_do_not_meet_end_to_end_is_not_a_loop() {
    // A cell walk that stitched a boundary out of a face's edges without following the vertices produced 64
    // coedges whose consecutive ends were not adjacent. The body closed, weighed correctly, and was refused by
    // nothing — so the chain is checked here.
    let body = box_body();
    validate(&body).expect("a box's loops are chains");

    let mut broken = body.clone();
    let loop_ = &mut broken.shells[0].faces[0].loops[0];
    loop_.coedges.swap(0, 2);
    assert_eq!(
        validate(&broken),
        Err(ValidationError::OpenLoop),
        "two coedges out of order are not a loop"
    );
}

#[test]
fn an_edge_that_leaves_a_cylinders_radius_is_off_the_cylinder() {
    use cadio_model::{CurveDef, SurfaceDef};

    // A line standing on the cylinder's radius is on it; the same line half a millimetre out is not.
    let cylinder = SurfaceDef::Cylinder {
        origin: Point3::new(0.0, 0.0, 0.0),
        axis: Vector3::new(0.0, 0.0, 1.0),
        radius: 5.0,
    };
    let standing = |across: f64| cadio_model::Body {
        ..carrier(
            cylinder.clone(),
            CurveDef::Line {
                origin: Point3::new(across, 0.0, 0.0),
                direction: Vector3::new(0.0, 0.0, 1.0),
                length: 3.0,
            },
            Point3::new(across, 0.0, 3.0),
            Point3::new(across, 0.0, 0.0),
        )
    };

    let on = standing(5.0);
    assert_ne!(
        validate(&on),
        Err(ValidationError::CurveOffSurface),
        "a line at the radius is on the cylinder"
    );
    assert_eq!(
        validate(&standing(5.5)),
        Err(ValidationError::CurveOffSurface),
        "a line half a millimetre out is off the cylinder"
    );
}

#[test]
fn an_edge_that_leaves_a_spheres_radius_is_off_the_sphere() {
    use cadio_model::{CurveDef, SurfaceDef};

    // A straight chord between two points of a sphere passes inside it, however exactly it starts and ends.
    let sphere = SurfaceDef::Sphere {
        centre: Point3::new(0.0, 0.0, 0.0),
        radius: 5.0,
    };
    let chord = carrier(
        sphere,
        CurveDef::Line {
            origin: Point3::new(5.0, 0.0, 0.0),
            direction: Vector3::new(0.0, 0.0, 1.0),
            length: 5.0,
        },
        Point3::new(5.0, 0.0, 5.0),
        Point3::new(5.0, 0.0, 0.0),
    );
    assert_eq!(
        validate(&chord),
        Err(ValidationError::CurveOffSurface),
        "a chord through a sphere is off it"
    );
}

#[test]
fn a_face_accepts_its_exact_surface_distance_limit() {
    use cadio_model::{CurveDef, SurfaceDef};

    let origin = Point3::new(0.0, 0.0, 0.0);
    let axis = Vector3::new(0.0, 0.0, 1.0);
    let plane = SurfaceDef::Plane {
        origin,
        normal: axis,
    };
    for (surface, a, b, limit) in [
        (
            plane.clone(),
            Point3::new(0.0, 0.0, 0.125),
            Point3::new(2.0, 0.0, 0.125),
            0.125,
        ),
        (
            SurfaceDef::Cylinder {
                origin,
                axis,
                radius: 4.0,
            },
            Point3::new(4.125, 0.0, 0.0),
            Point3::new(4.125, 0.0, 2.0),
            0.125,
        ),
        (
            SurfaceDef::Offset {
                base: Box::new(plane),
                distance: 2.0,
            },
            Point3::new(0.0, 0.0, 2.125),
            Point3::new(2.0, 0.0, 2.125),
            0.125,
        ),
        (
            SurfaceDef::Sphere {
                centre: origin,
                radius: 4.875,
            },
            Point3::new(4.0, 0.0, 0.0),
            Point3::new(5.0, 0.0, 0.0),
            0.875,
        ),
    ] {
        let mut body = carrier(surface, CurveDef::line(a, b), a, b);
        body.kind = cadio_model::BodyKind::Sheet;
        body.shells[0].faces.truncate(1);
        body.shells[0].faces[0].tolerance.linear = limit;
        for edge in &mut body.edges {
            edge.tolerance.linear = limit;
        }
        for vertex in &mut body.vertices {
            vertex.tolerance.linear = limit;
        }
        assert_eq!(validate(&body), Ok(()), "{:?}", body.surfaces[0]);
        body.shells[0].faces[0].tolerance.linear = limit - 0.0625;
        assert_eq!(validate(&body), Err(ValidationError::CurveOffSurface));
    }
}

#[test]
fn surface_checks_see_a_curve_that_leaves_the_face_between_its_ends() {
    use cadio_model::{CurveDef, NurbsCurve, SurfaceDef};

    let origin = Point3::new(0.0, 0.0, 0.0);
    let axis = Vector3::new(0.0, 0.0, 1.0);
    for (surface, controls) in [
        (
            SurfaceDef::Cylinder {
                origin,
                axis,
                radius: 4.0,
            },
            [
                Point3::new(4.0, 0.0, 0.0),
                Point3::new(5.0, 0.0, 1.0),
                Point3::new(4.0, 0.0, 2.0),
            ],
        ),
        (
            SurfaceDef::Offset {
                base: Box::new(SurfaceDef::Plane {
                    origin,
                    normal: axis,
                }),
                distance: 2.0,
            },
            [
                Point3::new(0.0, 0.0, 2.0),
                Point3::new(1.0, 0.0, 3.0),
                Point3::new(2.0, 0.0, 2.0),
            ],
        ),
        (
            SurfaceDef::Sphere {
                centre: origin,
                radius: 4.0,
            },
            [
                Point3::new(4.0, 0.0, 0.0),
                Point3::new(2.0, 2.0, 0.0),
                Point3::new(0.0, 4.0, 0.0),
            ],
        ),
    ] {
        let [a, _, b] = controls;
        let mut body = carrier(surface, CurveDef::line(a, b), a, b);
        body.kind = cadio_model::BodyKind::Sheet;
        body.shells[0].faces.truncate(1);
        body.curves[0] = CurveDef::Nurbs(
            NurbsCurve::new(
                2,
                controls.to_vec(),
                vec![1.0; 3],
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .expect("quadratic test curve"),
        );
        assert_eq!(
            validate(&body),
            Err(ValidationError::CurveOffSurface),
            "{:?}",
            body.surfaces[0]
        );
    }
}

#[test]
fn a_boolean_body_has_loops_that_are_chains() {
    // The cell walk collects a face's edges from the cell it bounds, which does not know what order they run in.
    // Before the walk followed the vertices, the Steinmetz body's loops were 64 coedges whose consecutive ends
    // were not adjacent — a body that closed and weighed correctly, refused only by the chain check. This judge
    // does not require the body to be otherwise valid (it is not: one of its edges is a chord where the boundary
    // is curved), only that its loops are chains.
    use cadio_kernel::capability::BooleanOperation;
    use cadio_kernel::solid_boolean::combine_bodies;

    let cylinder = |about_z: bool| {
        let plane = if about_z {
            Plane::new(
                Point3::new(0.0, 0.0, 0.0),
                Vector3::new(0.0, 0.0, 1.0),
                Vector3::new(1.0, 0.0, 0.0),
            )
        } else {
            Plane::new(
                Point3::new(0.0, 0.0, 0.0),
                Vector3::new(1.0, 0.0, 0.0),
                Vector3::new(0.0, 0.0, 1.0),
            )
        };
        extrude_on(
            &Profile::circle(5.0),
            plane,
            Limit::offset(6.0),
            Limit::offset(6.0),
            Tolerance::default(),
        )
        .expect("a cylinder")
    };
    let body = combine_bodies(
        &cylinder(true),
        &cylinder(false),
        BooleanOperation::Intersection,
        Tolerance::default(),
    )
    .expect("the entries intersect two curved bodies");
    assert_ne!(
        validate(&body),
        Err(ValidationError::OpenLoop),
        "every loop of a boolean body is a chain"
    );
}
