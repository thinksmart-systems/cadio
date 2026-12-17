//! Does every face point out of its body?
//!
//! A face's outward direction is its surface's own normal, turned round when the face's `sense` says
//! the material is on the other side. This walks every face of a closed body, steps a little way along
//! that direction from a point of the face, and asks the body whether the step left it — which is what
//! "outward" means. It is the audit the curved-face assembly needs: a bore's wall and a ball's
//! hemisphere must both answer yes.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::interference::Prepared;
use cadio_kernel::{Limit, extrude, extrude_on};
use cadio_model::{
    Body, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Plane, Point3, Profile, Sense,
    Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

fn id(value: u64) -> EntityId {
    EntityId::new(value)
}

/// The surface's own normal at a point of it, when the surface is one this audit understands.
fn surface_normal(surface: &SurfaceDef, point: Point3) -> Option<Vector3> {
    match surface {
        SurfaceDef::Plane { normal, .. } => Some(*normal),
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius: _,
        } => {
            let offset = Vector3::from(point) - Vector3::from(*origin);
            let across = offset - *axis * offset.dot(*axis);
            across.normalized()
        }
        SurfaceDef::Sphere { centre, .. } => {
            (Vector3::from(point) - Vector3::from(*centre)).normalized()
        }
        _ => None,
    }
}

/// One point on each face, and whether the face points out of the body there.
fn outward_report(body: &Body, tolerance: Tolerance) -> Vec<(u64, bool, String)> {
    let prepared = Prepared::of(body, tolerance).expect("a prepared body");
    let triangles: std::collections::BTreeMap<EntityId, Vec<cadio_kernel::tessellate::Triangle>> =
        cadio_kernel::tessellate::tessellate_faces(body, tolerance)
            .expect("a mesh per face")
            .into_iter()
            .collect();
    let mut report = Vec::new();
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        let Some(surface) = body.surface(face.surface) else {
            continue;
        };
        // A point of the face: the middle of one of its own triangles, so the probe is on the face
        // and not on the seam between two of them.
        let Some(probe_point) =
            triangles
                .get(&face.id)
                .and_then(|mesh| mesh.first())
                .map(|triangle| {
                    Point3::new(
                        (triangle.a.x + triangle.b.x + triangle.c.x) / 3.0,
                        (triangle.a.y + triangle.b.y + triangle.c.y) / 3.0,
                        (triangle.a.z + triangle.b.z + triangle.c.z) / 3.0,
                    )
                })
        else {
            report.push((face.id.value(), false, "no triangle".to_owned()));
            continue;
        };
        let Some(normal) = surface_normal(surface, probe_point) else {
            report.push((face.id.value(), false, "surface not audited".to_owned()));
            continue;
        };
        let outward = if face.sense == Sense::Forward {
            normal
        } else {
            normal * -1.0
        };
        // Step from a point just **inside** the face to one just outside it: a probe on the surface
        // itself is a boundary point, and the parity ray answers a boundary point either way.
        let step = 2e-2;
        let inside = Point3::new(
            probe_point.x - outward.x * step,
            probe_point.y - outward.y * step,
            probe_point.z - outward.z * step,
        );
        let outside = Point3::new(
            probe_point.x + outward.x * step,
            probe_point.y + outward.y * step,
            probe_point.z + outward.z * step,
        );
        let entered = prepared.contains([inside.x, inside.y, inside.z]);
        let leaves = entered && !prepared.contains([outside.x, outside.y, outside.z]);
        report.push((
            face.id.value(),
            leaves,
            format!("{:?} at {probe_point:?}", surface),
        ));
    }
    report
}

fn ring(radius: f64, height: f64, base: u64) -> (Vec<CurveDef>, Vec<Edge>, Vec<Vertex>) {
    // The curves go into the body's list in the order the rings are concatenated, so a ring's own
    // curve indices have to start where its four arcs will land.
    let curve_base = (base / 100) as usize * 4;
    let quarter = std::f64::consts::FRAC_PI_2;
    let curves = (0..4usize)
        .map(|step| CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, height),
            normal: Vector3::new(0.0, 0.0, 1.0),
            radius,
            start: step as f64 * quarter,
            span: quarter,
        })
        .collect();
    let edges = (0..4usize)
        .map(|step| Edge {
            id: id(base + 20 + step as u64),
            curve: CurveRef(curve_base + step),
            vertices: [
                id(base + 10 + step as u64),
                id(base + 10 + ((step + 1) % 4) as u64),
            ],
            tolerance: cadio_model::Tolerance::default(),
        })
        .collect();
    let vertices = (0..4usize)
        .map(|step| Vertex {
            id: id(base + 10 + step as u64),
            point: Point3::new(
                radius * (step as f64 * quarter).cos(),
                radius * (step as f64 * quarter).sin(),
                height,
            ),
            tolerance: cadio_model::Tolerance::default(),
        })
        .collect();
    (curves, edges, vertices)
}

/// A ball of two hemispheres.
fn ball(radius: f64) -> Body {
    let (curves, edges, vertices) = ring(radius, 0.0, 0);
    let walk = |sense: Sense| Loop {
        internal: false,
        split: None,
        coedges: (0..4)
            .map(|step| Coedge {
                pcurve: None,
                edge: id(20 + step as u64),
                sense,
            })
            .collect(),
    };
    Body {
        kind: cadio_model::BodyKind::Solid,
        id: id(5),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                // Both halves face out of the ball — away from the sphere's centre — so both are
                // forward; the seam's edge is walked one way by each, which is what closes it.
                Face {
                    domain: None,
                    id: id(3),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![walk(Sense::Forward)],
                    tolerance: cadio_model::Tolerance::default(),
                },
                Face {
                    domain: None,
                    id: id(4),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![walk(Sense::Reversed)],
                    tolerance: cadio_model::Tolerance::default(),
                },
            ],
        }],
        edges,
        vertices,
        surfaces: vec![SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), radius)],
        curves,
        tolerance: Tolerance::default(),
    }
}

/// Every face of a box, a cylinder and a ball points out of its own body.
#[test]
fn every_face_of_every_built_body_points_outward() {
    let tolerance = Tolerance::default();
    let bodies: Vec<(&str, Body)> = vec![
        (
            "box",
            extrude(
                &Profile::rectangle(20.0, 10.0),
                Limit::offset(5.0),
                Limit::offset(5.0),
                tolerance,
            )
            .expect("a box"),
        ),
        (
            "cylinder",
            extrude_on(
                &Profile::circle(5.0),
                Plane::new(
                    Point3::new(0.0, 0.0, 0.0),
                    Vector3::new(0.0, 0.0, 1.0),
                    Vector3::new(1.0, 0.0, 0.0),
                ),
                Limit::offset(5.0),
                Limit::offset(5.0),
                tolerance,
            )
            .expect("a cylinder"),
        ),
        ("ball", ball(5.0)),
    ];
    for (name, body) in bodies {
        let report = outward_report(&body, tolerance);
        let wrong: Vec<(u64, String)> = report
            .iter()
            .filter(|(_, leaves, _)| !*leaves)
            .map(|(face, _, what)| (*face, what.clone()))
            .collect();
        assert!(
            wrong.is_empty(),
            "{name}: {} of {} faces point inward: {wrong:?}",
            wrong.len(),
            report.len()
        );
    }
}

fn assert_mesh_normals_match_sense(name: &str, body: &Body, tolerance: Tolerance) {
    let meshes = cadio_kernel::tessellate::tessellate_faces(body, tolerance).expect("meshed");
    let mesh_map: std::collections::BTreeMap<EntityId, Vec<cadio_kernel::tessellate::Triangle>> =
        meshes.into_iter().collect();
    for face in body.shells.iter().flat_map(|shell| &shell.faces) {
        let Some(surface) = body.surface(face.surface) else {
            continue;
        };
        let tris = mesh_map.get(&face.id).expect("face mesh");
        assert!(
            !tris.is_empty(),
            "{name}: face {} has no triangles",
            face.id
        );
        for tri in tris {
            let mid = Point3::new(
                (tri.a.x + tri.b.x + tri.c.x) / 3.0,
                (tri.a.y + tri.b.y + tri.c.y) / 3.0,
                (tri.a.z + tri.b.z + tri.c.z) / 3.0,
            );
            let Some(geom_n) = surface_normal(surface, mid) else {
                continue;
            };
            let expected = if face.sense == Sense::Forward {
                geom_n
            } else {
                geom_n * -1.0
            };
            let ab = Vector3::from(tri.b) - Vector3::from(tri.a);
            let ac = Vector3::from(tri.c) - Vector3::from(tri.a);
            assert!(
                ab.cross(ac).dot(expected) > 0.0,
                "{name}: face {} ({:?}, sense {:?}) triangle points inward at {mid:?}",
                face.id,
                surface,
                face.sense
            );
        }
    }
}

#[test]
fn extruded_split_arc_bore_concave_notch_and_mirrors_orient_outward() {
    use cadio_model::{Point2, Segment, Turn};

    let tolerance = Tolerance::default();
    let ccw_rect = vec![
        Segment::Line {
            from: Point2::new(6.0, 0.0),
            to: Point2::new(30.0, 0.0),
        },
        Segment::Line {
            from: Point2::new(30.0, 0.0),
            to: Point2::new(30.0, 20.0),
        },
        Segment::Line {
            from: Point2::new(30.0, 20.0),
            to: Point2::new(6.0, 20.0),
        },
        Segment::Line {
            from: Point2::new(6.0, 20.0),
            to: Point2::new(6.0, 0.0),
        },
    ];
    // Two CW semicircles matching SVG/DXF `<circle>` import conventions.
    let cx = 14.0;
    let cy = 12.0;
    let r = 3.2;
    let cw_hole = vec![
        Segment::Arc {
            centre: Point2::new(cx, cy),
            radius: r,
            from: Point2::new(cx + r, cy),
            to: Point2::new(cx - r, cy),
            turn: Turn::Cw,
        },
        Segment::Arc {
            centre: Point2::new(cx, cy),
            radius: r,
            from: Point2::new(cx - r, cy),
            to: Point2::new(cx + r, cy),
            turn: Turn::Cw,
        },
    ];
    let yz_plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
    );
    let bored_profile = Profile::from_loops(vec![ccw_rect, cw_hole]);
    let bored = extrude(
        &bored_profile,
        Limit::offset(2.5),
        Limit::offset(2.5),
        tolerance,
    )
    .expect("extrude bored");
    let bored_yz = bored.mirrored(yz_plane);
    let bored_xy = bored.mirrored(Plane::xy());

    // Concave outer CW semicircular notch along the top edge.
    let notch_loop = vec![
        Segment::Line {
            from: Point2::new(6.0, 0.0),
            to: Point2::new(30.0, 0.0),
        },
        Segment::Line {
            from: Point2::new(30.0, 0.0),
            to: Point2::new(30.0, 20.0),
        },
        Segment::Line {
            from: Point2::new(30.0, 20.0),
            to: Point2::new(22.0, 20.0),
        },
        Segment::Arc {
            centre: Point2::new(18.0, 20.0),
            radius: 4.0,
            from: Point2::new(22.0, 20.0),
            to: Point2::new(14.0, 20.0),
            turn: Turn::Cw,
        },
        Segment::Line {
            from: Point2::new(14.0, 20.0),
            to: Point2::new(6.0, 20.0),
        },
        Segment::Line {
            from: Point2::new(6.0, 20.0),
            to: Point2::new(6.0, 0.0),
        },
    ];
    let notched_profile = Profile::from_loops(vec![notch_loop]);
    let notched = extrude(
        &notched_profile,
        Limit::offset(2.5),
        Limit::offset(2.5),
        tolerance,
    )
    .expect("extrude notched");
    let notched_yz = notched.mirrored(yz_plane);

    let expected_notched_vol = (24.0 * 20.0 - 0.5 * std::f64::consts::PI * 16.0) * 5.0;
    assert!(
        (cadio_kernel::mass::volume(&notched) - expected_notched_vol).abs() < 1e-4,
        "notched volume mismatch: {} vs {expected_notched_vol}",
        cadio_kernel::mass::volume(&notched)
    );
    assert!(
        (cadio_kernel::mass::volume(&notched_yz) - expected_notched_vol).abs() < 1e-4,
        "mirrored notched volume mismatch: {} vs {expected_notched_vol}",
        cadio_kernel::mass::volume(&notched_yz)
    );

    for (name, body) in [
        ("split-arc bore", bored),
        ("split-arc bore mirror yz", bored_yz),
        ("split-arc bore mirror xy", bored_xy),
        ("concave notch", notched),
        ("concave notch mirror yz", notched_yz),
    ] {
        let report = outward_report(&body, tolerance);
        let wrong: Vec<(u64, String)> = report
            .iter()
            .filter(|(_, leaves, _)| !*leaves)
            .map(|(face, _, what)| (*face, what.clone()))
            .collect();
        assert!(
            wrong.is_empty(),
            "{name}: {} of {} faces point inward: {wrong:?}",
            wrong.len(),
            report.len()
        );
        assert_mesh_normals_match_sense(name, &body, tolerance);
    }
}
