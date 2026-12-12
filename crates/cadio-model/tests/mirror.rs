//! Exact B-Rep reflection and closed-schema Wave 20 command contracts.

use std::collections::BTreeMap;

use cadio_model::commands::{
    ACTIVATE_CONFIGURATION, ASSEMBLY, ActivateConfigurationParams, MIRROR, MirrorParams, NAMES,
    PATTERN_CIRCULAR, PATTERN_LINEAR, PatternCircularParams, PatternLinearParams,
    REMOVE_CONFIGURATION, RemoveConfigurationParams, SET_CONFIGURATION, SetConfigurationParams,
    validate_record,
};
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, NurbsCurve,
    NurbsSurface, PCurve, Plane, Point2, Point3, Sense, Shell, SurfaceDef, SurfaceRef, Sweep,
    Tolerance, Vector3, Vertex,
};
use serde_json::json;

fn id(value: u64) -> EntityId {
    EntityId::new(value)
}

fn reflect_point(plane: Plane, p: Point3) -> Point3 {
    let n = plane.normal.normalized().expect("test plane has a normal");
    p + n * (-2.0 * (p - plane.origin).dot(n))
}

fn reflect_vector(plane: Plane, v: Vector3) -> Vector3 {
    let n = plane.normal.normalized().expect("test plane has a normal");
    v - n * (2.0 * v.dot(n))
}

fn assert_point_close(actual: Point3, expected: Point3, label: &str) {
    let dist = actual.distance(expected);
    assert!(
        dist < 1e-10,
        "{label}: expected {expected:?}, got {actual:?} (dist {dist})"
    );
}

fn assert_vec_close(actual: Vector3, expected: Vector3, label: &str) {
    let dist = (actual - expected).length();
    assert!(
        dist < 1e-10,
        "{label}: expected {expected:?}, got {actual:?} (dist {dist})"
    );
}

fn tilted_mirror_plane() -> Plane {
    Plane::new(
        Point3::new(3.0, -2.0, 5.0),
        Vector3::new(1.0, 2.0, -1.5),
        Vector3::new(0.0, 1.0, 0.0),
    )
}

fn sample_box_body() -> Body {
    let tol = Tolerance::default();
    let vertices = vec![
        Vertex {
            id: id(2),
            point: Point3::new(1.0, 0.0, 0.0),
            tolerance: tol,
        },
        Vertex {
            id: id(3),
            point: Point3::new(3.0, 0.0, 0.0),
            tolerance: tol,
        },
        Vertex {
            id: id(4),
            point: Point3::new(3.0, 2.0, 0.0),
            tolerance: tol,
        },
        Vertex {
            id: id(5),
            point: Point3::new(1.0, 2.0, 0.0),
            tolerance: tol,
        },
        Vertex {
            id: id(6),
            point: Point3::new(1.0, 0.0, 4.0),
            tolerance: tol,
        },
        Vertex {
            id: id(7),
            point: Point3::new(3.0, 0.0, 4.0),
            tolerance: tol,
        },
        Vertex {
            id: id(8),
            point: Point3::new(3.0, 2.0, 4.0),
            tolerance: tol,
        },
        Vertex {
            id: id(9),
            point: Point3::new(1.0, 2.0, 4.0),
            tolerance: tol,
        },
    ];
    let edge_pairs = [
        (10, 2, 3),
        (11, 3, 4),
        (12, 4, 5),
        (13, 5, 2),
        (14, 6, 7),
        (15, 7, 8),
        (16, 8, 9),
        (17, 9, 6),
        (18, 2, 6),
        (19, 3, 7),
        (20, 4, 8),
        (21, 5, 9),
    ];
    let pos = |vid: u64| vertices[(vid - 2) as usize].point;
    let mut curves = Vec::new();
    let mut edges = Vec::new();
    for (eid, a, b) in edge_pairs {
        let curve_ref = CurveRef(curves.len());
        curves.push(CurveDef::line(pos(a), pos(b)));
        edges.push(Edge {
            id: id(eid),
            curve: curve_ref,
            vertices: [id(a), id(b)],
            tolerance: tol,
        });
    }
    let dummy_pcurve = Some(PCurve::Line2 {
        from: Point2::new(0.0, 0.0),
        to: Point2::new(1.0, 0.0),
    });
    let mk_face = |fid: u64, sref: usize, coedges: Vec<(u64, Sense)>, domain: Domain| Face {
        id: id(fid),
        surface: SurfaceRef(sref),
        sense: Sense::Forward,
        loops: vec![Loop {
            coedges: coedges
                .into_iter()
                .map(|(e, s)| Coedge {
                    edge: id(e),
                    sense: s,
                    pcurve: dummy_pcurve.clone(),
                })
                .collect(),
            split: None,
            internal: false,
        }],
        domain: Some(domain),
        tolerance: tol,
    };
    let surfaces = vec![
        SurfaceDef::plane(Point3::new(1.0, 0.0, 0.0), Vector3::new(0.0, 0.0, -1.0)),
        SurfaceDef::plane(Point3::new(1.0, 0.0, 4.0), Vector3::new(0.0, 0.0, 1.0)),
        SurfaceDef::plane(Point3::new(1.0, 0.0, 0.0), Vector3::new(0.0, -1.0, 0.0)),
        SurfaceDef::plane(Point3::new(3.0, 0.0, 0.0), Vector3::new(1.0, 0.0, 0.0)),
        SurfaceDef::plane(Point3::new(3.0, 2.0, 0.0), Vector3::new(0.0, 1.0, 0.0)),
        SurfaceDef::plane(Point3::new(1.0, 2.0, 0.0), Vector3::new(-1.0, 0.0, 0.0)),
    ];
    let faces = vec![
        mk_face(
            30,
            0,
            vec![
                (13, Sense::Reversed),
                (12, Sense::Reversed),
                (11, Sense::Reversed),
                (10, Sense::Reversed),
            ],
            Domain::new(-2.0, 0.0, -2.0, 0.0),
        ),
        mk_face(
            31,
            1,
            vec![
                (14, Sense::Forward),
                (15, Sense::Forward),
                (16, Sense::Forward),
                (17, Sense::Forward),
            ],
            Domain::new(0.0, 2.0, -2.0, 0.0),
        ),
        mk_face(
            32,
            2,
            vec![
                (10, Sense::Forward),
                (19, Sense::Forward),
                (14, Sense::Reversed),
                (18, Sense::Reversed),
            ],
            Domain::new(0.0, 4.0, 0.0, 2.0),
        ),
        mk_face(
            33,
            3,
            vec![
                (11, Sense::Forward),
                (20, Sense::Forward),
                (15, Sense::Reversed),
                (19, Sense::Reversed),
            ],
            Domain::new(0.0, 2.0, -4.0, 0.0),
        ),
        mk_face(
            34,
            4,
            vec![
                (12, Sense::Forward),
                (21, Sense::Forward),
                (16, Sense::Reversed),
                (20, Sense::Reversed),
            ],
            Domain::new(-4.0, 0.0, -2.0, 0.0),
        ),
        mk_face(
            35,
            5,
            vec![
                (13, Sense::Forward),
                (18, Sense::Forward),
                (17, Sense::Reversed),
                (21, Sense::Reversed),
            ],
            Domain::new(-2.0, 0.0, -4.0, 0.0),
        ),
    ];
    Body {
        id: id(1),
        kind: BodyKind::Solid,
        sweep: Some(Sweep {
            plane: Plane::xy(),
            below: 0.0,
            above: 4.0,
        }),
        shells: vec![Shell::new(faces)],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: tol,
    }
}

#[test]
fn plane_sweep_and_surfaces_reflect_across_arbitrary_plane() {
    let mirror = tilted_mirror_plane();
    let p = Plane::new(
        Point3::new(1.0, 2.0, 3.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let mp = p.mirrored(mirror);
    assert_point_close(mp.origin, reflect_point(mirror, p.origin), "plane origin");
    assert_vec_close(mp.normal, reflect_vector(mirror, p.normal), "plane normal");
    assert_vec_close(mp.x_axis, reflect_vector(mirror, p.x_axis), "plane x_axis");

    let twice_p = mp.mirrored(mirror);
    assert_point_close(twice_p.origin, p.origin, "plane origin involution");
    assert_vec_close(twice_p.normal, p.normal, "plane normal involution");
    assert_vec_close(twice_p.x_axis, p.x_axis, "plane x_axis involution");

    let sweep = Sweep {
        plane: p,
        below: 2.0,
        above: 5.0,
    };
    let ms = sweep.mirrored(mirror);
    assert_eq!(ms.below, 2.0);
    assert_eq!(ms.above, 5.0);
    assert_point_close(ms.plane.origin, mp.origin, "sweep plane origin");

    let cyl = SurfaceDef::cylinder(
        Point3::new(2.0, -1.0, 4.0),
        Vector3::new(0.0, 1.0, 1.0),
        3.5,
    );
    let mcyl = cyl.mirrored(mirror);
    match (&cyl, &mcyl) {
        (
            SurfaceDef::Cylinder {
                origin: o1,
                axis: a1,
                radius: r1,
            },
            SurfaceDef::Cylinder {
                origin: o2,
                axis: a2,
                radius: r2,
            },
        ) => {
            assert_point_close(*o2, reflect_point(mirror, *o1), "cyl origin");
            assert_vec_close(*a2, reflect_vector(mirror, *a1), "cyl axis");
            assert_eq!(r1, r2);
        }
        _ => panic!("expected cylinder"),
    }

    let cone = SurfaceDef::cone(Point3::new(0.0, 1.0, 2.0), Vector3::new(0.0, 0.0, 1.0), 0.5);
    let mcone = cone.mirrored(mirror);
    match (&cone, &mcone) {
        (
            SurfaceDef::Cone {
                apex: a1,
                axis: ax1,
                slope: s1,
            },
            SurfaceDef::Cone {
                apex: a2,
                axis: ax2,
                slope: s2,
            },
        ) => {
            assert_point_close(*a2, reflect_point(mirror, *a1), "cone apex");
            assert_vec_close(*ax2, reflect_vector(mirror, *ax1), "cone axis");
            assert_eq!(s1, s2);
        }
        _ => panic!("expected cone"),
    }

    let sphere = SurfaceDef::sphere(Point3::new(1.0, -2.0, 3.0), 6.0);
    let msphere = sphere.mirrored(mirror);
    assert_eq!(
        msphere,
        SurfaceDef::sphere(reflect_point(mirror, Point3::new(1.0, -2.0, 3.0)), 6.0)
    );

    let ext = SurfaceDef::Extrusion {
        generator: Box::new(CurveDef::arc(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            2.0,
            0.2,
            1.4,
        )),
        direction: Vector3::new(0.0, 0.0, 5.0),
    };
    let mext = ext.mirrored(mirror);
    if let SurfaceDef::Extrusion {
        generator,
        direction,
    } = mext
    {
        assert_vec_close(
            direction,
            reflect_vector(mirror, Vector3::new(0.0, 0.0, 5.0)),
            "extrusion dir",
        );
        assert_point_close(
            generator.point_at(0.5),
            reflect_point(
                mirror,
                match &ext {
                    SurfaceDef::Extrusion { generator, .. } => generator.point_at(0.5),
                    _ => unreachable!(),
                },
            ),
            "extrusion generator midpoint",
        );
    } else {
        panic!("expected extrusion");
    }
}

#[test]
fn partial_arcs_full_circles_ellipses_seams_and_nurbs_reflect_exactly() {
    let mirror = tilted_mirror_plane();

    // 1. Half-arc / partial arc
    let arc = CurveDef::Circle {
        centre: Point3::new(4.0, 1.0, -2.0),
        normal: Vector3::new(0.3, -0.5, 0.8).normalized().unwrap(),
        radius: 5.0,
        start: 0.4,
        span: std::f64::consts::PI,
    };
    let marc = arc.mirrored(mirror);
    if let (CurveDef::Circle { span: s1, .. }, CurveDef::Circle { span: s2, .. }) = (&arc, &marc) {
        assert!((*s2 + *s1).abs() < 1e-12, "span must negate on mirror");
    } else {
        panic!("expected circle");
    }
    for step in 0..=16 {
        let t = step as f64 / 16.0;
        assert_point_close(
            marc.point_at(t),
            reflect_point(mirror, arc.point_at(t)),
            &format!("arc at {t}"),
        );
        assert_point_close(
            marc.mirrored(mirror).point_at(t),
            arc.point_at(t),
            &format!("arc involution at {t}"),
        );
    }

    // 2. Full circle across XY and tilted plane
    let full = CurveDef::circle(Point3::new(1.0, 2.0, 3.0), Vector3::new(0.0, 0.0, 1.0), 3.5);
    let mfull = full.mirrored(Plane::xy());
    assert!(mfull.is_closed());
    for step in 0..=12 {
        let t = step as f64 / 12.0;
        assert_point_close(
            mfull.point_at(t),
            reflect_point(Plane::xy(), full.point_at(t)),
            &format!("full circle xy at {t}"),
        );
    }

    // 3. Partial ellipse
    let mut ellipse = CurveDef::ellipse(
        Point3::new(-1.0, 3.0, 2.0),
        Vector3::new(0.0, 1.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
        4.0,
        1.5,
    );
    if let CurveDef::Ellipse { start, span, .. } = &mut ellipse {
        *start = 0.25;
        *span = 1.9;
    }
    let mellipse = ellipse.mirrored(mirror);
    for step in 0..=16 {
        let t = step as f64 / 16.0;
        assert_point_close(
            mellipse.point_at(t),
            reflect_point(mirror, ellipse.point_at(t)),
            &format!("ellipse at {t}"),
        );
        assert_point_close(
            mellipse.mirrored(mirror).point_at(t),
            ellipse.point_at(t),
            &format!("ellipse involution at {t}"),
        );
    }

    // 4. CylinderSeam
    let seam = CurveDef::CylinderSeam {
        first_origin: Point3::new(0.0, 0.0, 0.0),
        first_axis: Vector3::new(0.0, 0.0, 1.0),
        second_origin: Point3::new(0.0, 0.0, 2.0),
        second_axis: Vector3::new(1.0, 0.0, 0.0),
        radius: 3.0,
        branch: true,
        start: 0.2,
        span: 1.1,
    };
    let mseam = seam.mirrored(mirror);
    for step in 0..=10 {
        let t = step as f64 / 10.0;
        assert_point_close(
            mseam.point_at(t),
            reflect_point(mirror, seam.point_at(t)),
            &format!("seam at {t}"),
        );
        assert_point_close(
            mseam.mirrored(mirror).point_at(t),
            seam.point_at(t),
            &format!("seam involution at {t}"),
        );
    }

    // 5. NURBS curve & surface
    let ncurve = CurveDef::Nurbs(
        NurbsCurve::new(
            2,
            vec![
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(1.0, 1.0, 0.5),
                Point3::new(0.0, 1.0, 1.0),
            ],
            vec![1.0, std::f64::consts::FRAC_1_SQRT_2, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .unwrap(),
    );
    let mncurve = ncurve.mirrored(mirror);
    for step in 0..=8 {
        let t = step as f64 / 8.0;
        assert_point_close(
            mncurve.point_at(t),
            reflect_point(mirror, ncurve.point_at(t)),
            "nurbs curve",
        );
    }

    let nsurf = NurbsSurface::new(
        1,
        1,
        vec![
            vec![Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 2.0, 1.0)],
            vec![Point3::new(3.0, 0.0, 0.5), Point3::new(3.0, 2.0, 1.5)],
        ],
        vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .unwrap();
    let mnsurf = nsurf.mirrored(mirror);
    assert_eq!(mnsurf.weights, nsurf.weights);
    assert_eq!(mnsurf.knots_u, nsurf.knots_u);
    assert_eq!(mnsurf.knots_v, nsurf.knots_v);
    for (r0, r1) in nsurf.control.iter().zip(&mnsurf.control) {
        for (p0, p1) in r0.iter().zip(r1) {
            assert_point_close(*p1, reflect_point(mirror, *p0), "nurbs surface control");
        }
    }
    assert_eq!(mnsurf.mirrored(mirror).control.len(), nsurf.control.len());
}

#[test]
fn body_mirrored_reverses_loops_flips_senses_clears_pcurves_and_is_an_involution() {
    let body = sample_box_body();
    let mirror_yz = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
    );
    let mirrored = body.mirrored(mirror_yz);

    assert_eq!(mirrored.id, body.id);
    assert_eq!(mirrored.kind, body.kind);
    assert_eq!(mirrored.tolerance, body.tolerance);
    assert_eq!(mirrored.edges.len(), body.edges.len());

    // Vertices reflect and keep IDs & tolerances
    for (before, after) in body.vertices.iter().zip(&mirrored.vertices) {
        assert_eq!(before.id, after.id);
        assert_eq!(before.tolerance, after.tolerance);
        assert_point_close(
            after.point,
            Point3::new(-before.point.x, before.point.y, before.point.z),
            "vertex mirrored across YZ",
        );
    }

    // Loops reverse coedges, flip coedge sense, clear pcurve, and preserve Face::sense
    for (f_before, f_after) in body.shells[0].faces.iter().zip(&mirrored.shells[0].faces) {
        assert_eq!(f_before.id, f_after.id);
        assert_eq!(f_before.surface, f_after.surface);
        assert_eq!(f_before.sense, f_after.sense);
        assert_eq!(f_before.tolerance, f_after.tolerance);

        let l_before = &f_before.loops[0];
        let l_after = &f_after.loops[0];
        assert_eq!(l_before.internal, l_after.internal);
        assert_eq!(l_before.coedges.len(), l_after.coedges.len());

        for (c_before, c_after) in l_before.coedges.iter().rev().zip(&l_after.coedges) {
            assert_eq!(c_before.edge, c_after.edge);
            assert_eq!(c_before.sense.flipped(), c_after.sense);
            assert!(c_after.pcurve.is_none(), "mirrored coedge clears pcurve");
        }
    }

    // Loop chain remains closed after reversal + sense flip
    for face in &mirrored.shells[0].faces {
        let coedges = &face.loops[0].coedges;
        for i in 0..coedges.len() {
            let cur = &coedges[i];
            let next = &coedges[(i + 1) % coedges.len()];
            let ends = |c: &Coedge| {
                let e = mirrored.edge(c.edge).unwrap();
                match c.sense {
                    Sense::Forward => (e.vertices[0], e.vertices[1]),
                    Sense::Reversed => (e.vertices[1], e.vertices[0]),
                }
            };
            assert_eq!(ends(cur).1, ends(next).0, "reversed loop remains chained");
        }
    }

    // Involution check across tilted plane
    let tilted = tilted_mirror_plane();
    let round_trip = body.mirrored(tilted).mirrored(tilted);
    for (v0, v2) in body.vertices.iter().zip(&round_trip.vertices) {
        assert_point_close(v2.point, v0.point, "body vertex involution");
    }
    for (c0, c2) in body.curves.iter().zip(&round_trip.curves) {
        assert_point_close(c2.point_at(0.0), c0.point_at(0.0), "curve start involution");
        assert_point_close(c2.point_at(1.0), c0.point_at(1.0), "curve end involution");
    }
    for (s0, s2) in body.surfaces.iter().zip(&round_trip.surfaces) {
        match (s0, s2) {
            (
                SurfaceDef::Plane {
                    origin: o0,
                    normal: n0,
                },
                SurfaceDef::Plane {
                    origin: o2,
                    normal: n2,
                },
            ) => {
                assert_point_close(*o2, *o0, "surface plane origin involution");
                assert_vec_close(*n2, *n0, "surface plane normal involution");
            }
            _ => panic!("expected plane"),
        }
    }
    for (f0, f2) in body.shells[0].faces.iter().zip(&round_trip.shells[0].faces) {
        assert_eq!(f0.loops[0].coedges.len(), f2.loops[0].coedges.len());
        for (c0, c2) in f0.loops[0].coedges.iter().zip(&f2.loops[0].coedges) {
            assert_eq!(c0.edge, c2.edge);
            assert_eq!(c0.sense, c2.sense);
        }
    }
}

#[test]
fn split_loop_index_adjusts_across_mirror_involution() {
    let mut body = sample_box_body();
    body.shells[0].faces[0].loops[0].split = Some(1);
    let mirror = tilted_mirror_plane();
    let once = body.mirrored(mirror);
    assert_eq!(once.shells[0].faces[0].loops[0].split, Some(3));
    let twice = once.mirrored(mirror);
    assert_eq!(twice.shells[0].faces[0].loops[0].split, Some(1));
}

#[test]
fn wave20_command_schemas_are_closed_path_free_and_validated() {
    // Existing slices remain untouched; ASSEMBLY now includes DRAG_DOF.
    assert_eq!(NAMES.len(), 9);
    assert_eq!(ASSEMBLY.len(), 6);
    assert_eq!(MIRROR, "doc.mirror");
    assert_eq!(PATTERN_LINEAR, "doc.pattern_linear");
    assert_eq!(PATTERN_CIRCULAR, "doc.pattern_circular");
    assert_eq!(SET_CONFIGURATION, "doc.set_configuration");
    assert_eq!(REMOVE_CONFIGURATION, "doc.remove_configuration");
    assert_eq!(ACTIVATE_CONFIGURATION, "doc.activate_configuration");

    // Valid deserialization + defaults
    let mirror: MirrorParams =
        serde_json::from_value(json!({ "id": "b1", "plane": "yz" })).expect("mirror");
    assert_eq!(mirror.name, None);
    assert_eq!(mirror.origin, None);
    assert_eq!(mirror.normal, None);
    assert_eq!(mirror.unit, None);
    validate_record(MIRROR, &serde_json::to_value(&mirror).unwrap()).unwrap();

    let linear: PatternLinearParams = serde_json::from_value(json!({
        "definition": "peg",
        "direction": [1.0, 0.0, 0.0],
        "count": 4,
        "spacing": 12.5
    }))
    .expect("linear pattern");
    assert_eq!(linear.offset, None);
    assert_eq!(linear.unit, None);
    validate_record(PATTERN_LINEAR, &serde_json::to_value(&linear).unwrap()).unwrap();

    let circular: PatternCircularParams = serde_json::from_value(json!({
        "definition": "hole",
        "origin": [0.0, 0.0, 0.0],
        "axis": [0.0, 0.0, 1.0],
        "count": 6
    }))
    .expect("circular pattern");
    assert_eq!(circular.angle_degrees, 360.0);
    assert_eq!(circular.unit, None);
    validate_record(PATTERN_CIRCULAR, &serde_json::to_value(&circular).unwrap()).unwrap();

    let mut parameters = BTreeMap::new();
    parameters.insert("width".to_owned(), 40.0);
    let set_cfg: SetConfigurationParams = serde_json::from_value(json!({
        "name": "large",
        "parameters": parameters,
        "description": "40mm variant"
    }))
    .expect("set configuration");
    validate_record(SET_CONFIGURATION, &serde_json::to_value(&set_cfg).unwrap()).unwrap();

    let rem_cfg: RemoveConfigurationParams =
        serde_json::from_value(json!({ "name": "large" })).expect("remove configuration");
    validate_record(
        REMOVE_CONFIGURATION,
        &serde_json::to_value(&rem_cfg).unwrap(),
    )
    .unwrap();

    let act_cfg: ActivateConfigurationParams =
        serde_json::from_value(json!({ "name": "large" })).expect("activate configuration");
    validate_record(
        ACTIVATE_CONFIGURATION,
        &serde_json::to_value(&act_cfg).unwrap(),
    )
    .unwrap();

    // Strict unknown-field rejection on every Wave 20 command struct
    assert!(serde_json::from_value::<MirrorParams>(json!({ "id": "b1", "extra": 1 })).is_err());
    assert!(
        serde_json::from_value::<PatternLinearParams>(json!({
            "definition": "peg",
            "direction": [1.0, 0.0, 0.0],
            "count": 2,
            "spacing": 5.0,
            "path": "/tmp/nope"
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<PatternCircularParams>(json!({
            "definition": "hole",
            "origin": [0.0, 0.0, 0.0],
            "axis": [0.0, 0.0, 1.0],
            "count": 3,
            "extra": true
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<SetConfigurationParams>(json!({
            "name": "large",
            "parameters": {},
            "file": "/etc/passwd"
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<RemoveConfigurationParams>(json!({
            "name": "large",
            "extra": 1
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<ActivateConfigurationParams>(json!({
            "name": "large",
            "extra": 1
        }))
        .is_err()
    );

    // Semantic rejections via validate_record
    assert!(validate_record(MIRROR, &json!({ "id": " " })).is_err());
    assert!(validate_record(MIRROR, &json!({ "id": "b1", "normal": [0.0, 0.0, 0.0] })).is_err());
    assert!(
        validate_record(
            PATTERN_LINEAR,
            &json!({ "definition": "peg", "direction": [1.0, 0.0, 0.0], "count": 0, "spacing": 5.0 })
        )
        .is_err()
    );
    assert!(
        validate_record(
            PATTERN_CIRCULAR,
            &json!({ "definition": "hole", "origin": [0.0, 0.0, 0.0], "axis": [0.0, 0.0, 0.0], "count": 3 })
        )
        .is_err()
    );
    assert!(validate_record(SET_CONFIGURATION, &json!({ "name": " ", "parameters": {} })).is_err());
    assert!(validate_record(REMOVE_CONFIGURATION, &json!({ "name": "" })).is_err());
    assert!(validate_record(ACTIVATE_CONFIGURATION, &json!({ "name": "" })).is_err());
}
