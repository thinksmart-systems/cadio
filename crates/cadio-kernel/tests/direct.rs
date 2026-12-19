#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::PI;

use cadio_kernel::boolean::{Hole, cut_through_hole};
use cadio_kernel::capability::Limit;
use cadio_kernel::direct::{delete_faces, move_faces, offset_faces, replace_face};
use cadio_kernel::error::KernelError;
use cadio_kernel::extrude::extrude;
use cadio_kernel::mass::{area, volume};
use cadio_kernel::revolve::revolve;
use cadio_kernel::validate::validate;
use cadio_model::{
    Body, BodyKind, Builder, CurveDef, EntityId, Face, Loop, NurbsSurface, Plane, Point2, Point3,
    Profile, Segment, Sense, Shell, SurfaceDef, Tolerance, Vector3,
};

fn make_box(w: f64, d: f64, h: f64) -> Body {
    let profile = Profile::rectangle(w, d);
    extrude(
        &profile,
        Limit::offset(h * 0.5),
        Limit::offset(h * 0.5),
        Tolerance::default(),
    )
    .expect("box")
}

fn make_cylinder(r: f64, h: f64) -> Body {
    let profile = Profile::circle(r);
    extrude(
        &profile,
        Limit::offset(h * 0.5),
        Limit::offset(h * 0.5),
        Tolerance::default(),
    )
    .expect("cylinder")
}

fn face_outward_normal(body: &Body, face: &Face) -> Option<Vector3> {
    let surf = body.surface(face.surface)?;
    let n = match surf {
        SurfaceDef::Plane { normal, .. } => normal.normalized()?,
        _ => return None,
    };
    Some(match face.sense {
        Sense::Forward => n,
        Sense::Reversed => n * -1.0,
    })
}

fn find_plane_face_by_normal(body: &Body, target: Vector3) -> EntityId {
    let target = target.normalized().expect("unit target");
    for shell in &body.shells {
        for face in &shell.faces {
            if let Some(n) = face_outward_normal(body, face)
                && n.dot(target) > 0.99
            {
                return face.id;
            }
        }
    }
    panic!("no plane face with normal {target:?}");
}

fn find_cylinder_faces(body: &Body) -> Vec<EntityId> {
    let mut ids = Vec::new();
    for shell in &body.shells {
        for face in &shell.faces {
            if let Some(SurfaceDef::Cylinder { .. }) = body.surface(face.surface) {
                ids.push(face.id);
            }
        }
    }
    ids
}

fn make_chamfered_box() -> Body {
    // 10x10x10 box [-5, 5]^3 with the (+X, +Z) edge chamfered by a 45-degree plane
    // passing through (3, 0, 5) and (5, 0, 3), i.e. x + z = 8.
    let bx = make_box(10.0, 10.0, 10.0);
    // Start from an extruded pentagon in XZ!
    let pts = [
        Point2::new(-5.0, -5.0),
        Point2::new(5.0, -5.0),
        Point2::new(5.0, 3.0),
        Point2::new(3.0, 5.0),
        Point2::new(-5.0, 5.0),
    ];
    let segs: Vec<Segment> = (0..pts.len())
        .map(|i| Segment::Line {
            from: pts[i],
            to: pts[(i + 1) % pts.len()],
        })
        .collect();
    let profile = Profile::from_segments(segs);
    let _ = bx;
    let xz_plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, -1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    cadio_kernel::extrude::extrude_on(
        &profile,
        xz_plane,
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("chamfered box")
}

fn make_sphere_body(radius: f64) -> Body {
    // Build a valid two-hemisphere closed sphere solid for direct modeling tests.
    let tol = Tolerance::for_scale(2.0 * radius);
    let mut b = Builder::new();
    let body_id = b.id();
    let v_id = b.id();
    let e_id = b.id();
    let f_top_id = b.id();
    let f_bot_id = b.id();

    let surf = SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), radius);
    let eq = CurveDef::circle(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        radius,
    );
    let p0 = eq.point_at(0.0);

    let mut body = Body {
        id: body_id,
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    id: f_top_id,
                    surface: cadio_model::SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        coedges: vec![cadio_model::Coedge {
                            edge: e_id,
                            sense: Sense::Forward,
                            pcurve: None,
                        }],
                        split: None,
                        internal: false,
                    }],
                    domain: None,
                    tolerance: tol,
                },
                Face {
                    id: f_bot_id,
                    surface: cadio_model::SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        coedges: vec![cadio_model::Coedge {
                            edge: e_id,
                            sense: Sense::Reversed,
                            pcurve: None,
                        }],
                        split: None,
                        internal: false,
                    }],
                    domain: None,
                    tolerance: tol,
                },
            ],
        }],
        edges: vec![cadio_model::Edge {
            id: e_id,
            curve: cadio_model::CurveRef(0),
            vertices: [v_id, v_id],
            tolerance: tol,
        }],
        vertices: vec![cadio_model::Vertex {
            id: v_id,
            point: p0,
            tolerance: tol,
        }],
        surfaces: vec![surf],
        curves: vec![eq],
        tolerance: tol,
    };
    cadio_kernel::pcurve::fill_pcurves(&mut body);
    body
}

#[test]
fn offset_faces_box_push_and_pull_exact_volume_and_area() {
    let bx = make_box(20.0, 20.0, 10.0);
    let top = find_plane_face_by_normal(&bx, Vector3::new(0.0, 0.0, 1.0));

    let pushed = offset_faces(&bx, &[top], 5.0).expect("push top");
    assert!(pushed.sweep.is_none());
    assert_eq!(validate(&pushed), Ok(()));
    assert!((volume(&pushed) - 6000.0).abs() < 1e-9);
    assert!((area(&pushed) - (2.0 * 400.0 + 4.0 * 300.0)).abs() < 1e-9);

    let pulled = offset_faces(&bx, &[top], -3.0).expect("pull top");
    assert!(pulled.sweep.is_none());
    assert_eq!(validate(&pulled), Ok(()));
    assert!((volume(&pulled) - 2800.0).abs() < 1e-9);
}

#[test]
fn offset_faces_box_multi_face_and_collapse_refusal() {
    let bx = make_box(20.0, 20.0, 10.0);
    let top = find_plane_face_by_normal(&bx, Vector3::new(0.0, 0.0, 1.0));
    let right = find_plane_face_by_normal(&bx, Vector3::new(1.0, 0.0, 0.0));

    let grown = offset_faces(&bx, &[top, right], 2.0).expect("offset two faces");
    assert!(grown.sweep.is_none());
    assert_eq!(validate(&grown), Ok(()));
    assert!((volume(&grown) - 22.0 * 20.0 * 12.0).abs() < 1e-9);

    let collapsed = offset_faces(&bx, &[top], -12.0);
    assert!(matches!(collapsed, Err(KernelError::Degenerate { .. })));
}

#[test]
fn offset_faces_cylinder_wall_and_collapse_refusal() {
    let cyl = make_cylinder(5.0, 10.0);
    let walls = find_cylinder_faces(&cyl);
    assert!(!walls.is_empty());

    let grown = offset_faces(&cyl, &walls, 2.0).expect("grow cylinder");
    assert!(grown.sweep.is_none());
    assert_eq!(validate(&grown), Ok(()));
    let expected_vol = PI * 49.0 * 10.0;
    let expected_area = 2.0 * PI * 49.0 + 2.0 * PI * 7.0 * 10.0;
    assert!((volume(&grown) - expected_vol).abs() < 1e-6);
    assert!((area(&grown) - expected_area).abs() < 1e-6);

    let collapsed = offset_faces(&cyl, &walls, -5.0);
    assert!(matches!(collapsed, Err(KernelError::Degenerate { .. })));
}

#[test]
fn offset_faces_through_hole_shrinks_and_enlarges_hole() {
    let plate = make_box(20.0, 20.0, 4.0);
    let holed = cut_through_hole(&plate, Hole::at(0.0, 0.0, 3.0)).expect("holed plate");
    let hole_walls = find_cylinder_faces(&holed);
    assert!(!hole_walls.is_empty());

    // Positive offset along hole's outward normal (into the hole) shrinks radius 3 -> 2.
    let smaller_hole = offset_faces(&holed, &hole_walls, 1.0).expect("shrink hole");
    assert!(smaller_hole.sweep.is_none());
    assert_eq!(validate(&smaller_hole), Ok(()));
    let expected_smaller = 1600.0 - PI * 4.0 * 4.0;
    assert!((volume(&smaller_hole) - expected_smaller).abs() < 1e-6);

    // Negative offset pulls hole wall into material, enlarging radius 3 -> 4.
    let larger_hole = offset_faces(&holed, &hole_walls, -1.0).expect("enlarge hole");
    assert_eq!(validate(&larger_hole), Ok(()));
    let expected_larger = 1600.0 - PI * 16.0 * 4.0;
    assert!((volume(&larger_hole) - expected_larger).abs() < 1e-6);
}

#[test]
fn offset_faces_cone_frustum() {
    // Revolve a trapezoid around Z: r goes from 4 at z=0 to 2 at z=4.
    let profile = Profile::from_segments(vec![
        Segment::Line {
            from: Point2::new(0.0001, 0.0),
            to: Point2::new(4.0, 0.0),
        },
        Segment::Line {
            from: Point2::new(4.0, 0.0),
            to: Point2::new(2.0, 4.0),
        },
        Segment::Line {
            from: Point2::new(2.0, 4.0),
            to: Point2::new(0.0001, 4.0),
        },
        Segment::Line {
            from: Point2::new(0.0001, 4.0),
            to: Point2::new(0.0001, 0.0),
        },
    ]);
    let xz_plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, -1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let body = revolve(
        &profile,
        xz_plane,
        cadio_model::Axis::Z,
        Tolerance::default(),
    )
    .expect("revolve");
    let cone_faces: Vec<EntityId> = body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|f| matches!(body.surface(f.surface), Some(SurfaceDef::Cone { .. })))
        .map(|f| f.id)
        .collect();
    assert!(!cone_faces.is_empty());

    let grown = offset_faces(&body, &cone_faces, 0.5).expect("offset cone");
    assert!(grown.sweep.is_none());
    assert_eq!(validate(&grown), Ok(()));
    let slope = -0.5_f64;
    let radial_shift = 0.5 * (1.0 + slope * slope).sqrt();
    let r0_new = 4.0 + radial_shift;
    let r1_new = 2.0 + radial_shift;
    let h = 4.0;
    let expected_vol = PI * h / 3.0 * (r0_new * r0_new + r0_new * r1_new + r1_new * r1_new)
        - PI * 0.0001 * 0.0001 * h;
    assert!((volume(&grown) - expected_vol).abs() < 1e-6);

    let collapsed = offset_faces(&body, &cone_faces, -10.0);
    assert!(matches!(collapsed, Err(KernelError::Degenerate { .. })));

    // Pushing top cap past the cone apex (apex is at z = 8.0, top cap at z = 4.0) must fail cleanly.
    let top_cap = find_plane_face_by_normal(&body, Vector3::new(0.0, 0.0, 1.0));
    let past_apex = offset_faces(&body, &[top_cap], 5.0);
    assert!(matches!(past_apex, Err(KernelError::Degenerate { .. })));
}

#[test]
fn offset_and_move_faces_sphere() {
    let sphere = make_sphere_body(5.0);
    let faces: Vec<EntityId> = sphere.shells[0].faces.iter().map(|f| f.id).collect();
    let grown = offset_faces(&sphere, &faces, 2.0).expect("grow sphere");
    assert_eq!(validate(&grown), Ok(()));
    for face in &grown.shells[0].faces {
        match grown.surface(face.surface) {
            Some(SurfaceDef::Sphere { radius, .. }) => assert!((*radius - 7.0).abs() < 1e-12),
            _ => panic!("expected sphere surface"),
        }
    }
    let expected_vol = 4.0 / 3.0 * PI * 7.0_f64.powi(3);
    let grown_mesh =
        cadio_kernel::tessellate(&grown, grown.tolerance).expect("tessellate grown sphere");
    let grown_mesh_vol = cadio_kernel::mesh_volume(&grown_mesh);
    assert!((grown_mesh_vol - expected_vol).abs() / expected_vol < 1e-2);

    let collapsed = offset_faces(&sphere, &faces, -5.0);
    assert!(matches!(collapsed, Err(KernelError::Degenerate { .. })));

    let delta = Vector3::new(1.0, 2.0, 5.0);
    let moved = move_faces(&sphere, &faces, delta).expect("move sphere");
    assert_eq!(validate(&moved), Ok(()));
    for face in &moved.shells[0].faces {
        match moved.surface(face.surface) {
            Some(SurfaceDef::Sphere { centre, radius }) => {
                assert!(centre.distance(Point3::new(1.0, 2.0, 5.0)) < 1e-12);
                assert!((*radius - 5.0).abs() < 1e-12);
            }
            _ => panic!("expected sphere surface"),
        }
    }
    let expected_moved_vol = 4.0 / 3.0 * PI * 5.0_f64.powi(3);
    let moved_mesh =
        cadio_kernel::tessellate(&moved, moved.tolerance).expect("tessellate moved sphere");
    let moved_mesh_vol = cadio_kernel::mesh_volume(&moved_mesh);
    assert!((moved_mesh_vol - expected_moved_vol).abs() / expected_moved_vol < 1e-2);
}

#[test]
fn move_faces_box_and_step_prism() {
    let bx = make_box(10.0, 10.0, 10.0);
    let right = find_plane_face_by_normal(&bx, Vector3::new(1.0, 0.0, 0.0));
    let moved = move_faces(&bx, &[right], Vector3::new(4.0, 0.0, 0.0)).expect("move +X face");
    assert!(moved.sweep.is_none());
    assert_eq!(validate(&moved), Ok(()));
    assert!((volume(&moved) - 1400.0).abs() < 1e-9);

    // L-shaped step prism: move the inner step vertical wall.
    let l_profile = Profile::from_segments(vec![
        Segment::Line {
            from: Point2::new(0.0, 0.0),
            to: Point2::new(10.0, 0.0),
        },
        Segment::Line {
            from: Point2::new(10.0, 0.0),
            to: Point2::new(10.0, 4.0),
        },
        Segment::Line {
            from: Point2::new(10.0, 4.0),
            to: Point2::new(5.0, 4.0),
        },
        Segment::Line {
            from: Point2::new(5.0, 4.0),
            to: Point2::new(5.0, 10.0),
        },
        Segment::Line {
            from: Point2::new(5.0, 10.0),
            to: Point2::new(0.0, 10.0),
        },
        Segment::Line {
            from: Point2::new(0.0, 10.0),
            to: Point2::new(0.0, 0.0),
        },
    ]);
    let l_body = extrude(
        &l_profile,
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("L body");
    // Step wall at x = 5 has outward normal (+1, 0, 0) and is one of two +X faces.
    let step_wall = l_body.shells[0]
        .faces
        .iter()
        .find(|f| {
            face_outward_normal(&l_body, f).is_some_and(|n| n.x > 0.99)
                && f.loops[0].coedges.iter().any(|c| {
                    l_body
                        .edge(c.edge)
                        .and_then(|e| l_body.vertex(e.vertices[0]))
                        .is_some_and(|v| (v.point.x - 5.0).abs() < 1e-6)
                })
        })
        .expect("step wall")
        .id;

    let widened =
        move_faces(&l_body, &[step_wall], Vector3::new(2.0, 0.0, 0.0)).expect("move step wall");
    assert_eq!(validate(&widened), Ok(()));
    // Original area = 10*4 + 5*6 = 70, height = 4 -> 280.
    // Moving x=5 wall to x=7 adds 2*6 = 12 to area -> 82 * 4 = 328.
    assert!((volume(&widened) - 328.0).abs() < 1e-9);
}

#[test]
fn move_faces_translates_through_hole_preserving_volume() {
    let plate = make_box(20.0, 20.0, 4.0);
    let holed = cut_through_hole(&plate, Hole::at(0.0, 0.0, 2.0)).expect("holed");
    let hole_walls = find_cylinder_faces(&holed);
    let expected_vol = volume(&holed);

    let moved = move_faces(&holed, &hole_walls, Vector3::new(3.0, -2.0, 0.0)).expect("move hole");
    assert!(moved.sweep.is_none());
    assert_eq!(validate(&moved), Ok(()));
    assert!((volume(&moved) - expected_vol).abs() < 1e-6);
}

#[test]
fn replace_face_tilts_box_top_and_refuses_unsupported_surface() {
    let bx = make_box(10.0, 10.0, 10.0);
    let top = find_plane_face_by_normal(&bx, Vector3::new(0.0, 0.0, 1.0));

    // Tilt top plane so z = 5 + 0.2 * x (passes through (0, 0, 5) with normal (-0.2, 0, 1)).
    let tilted = SurfaceDef::plane(Point3::new(0.0, 0.0, 5.0), Vector3::new(-0.2, 0.0, 1.0));
    let replaced = replace_face(&bx, top, tilted, Sense::Forward).expect("replace top face");
    assert!(replaced.sweep.is_none());
    assert_eq!(validate(&replaced), Ok(()));
    // Mean height is still 10 (z goes from -5 to 5 + 0.2*x, symmetric around x=0), so volume = 1000.
    assert!((volume(&replaced) - 1000.0).abs() < 1e-9);

    // Unsupported surface variant (Extrusion) must be refused honestly via wildcard arm.
    let unsupported_surf = SurfaceDef::Extrusion {
        generator: Box::new(CurveDef::line(
            Point3::new(0.0, 0.0, 0.0),
            Point3::new(1.0, 0.0, 0.0),
        )),
        direction: Vector3::new(0.0, 1.0, 0.0),
    };
    let refused = replace_face(&bx, top, unsupported_surf, Sense::Forward);
    assert!(matches!(refused, Err(KernelError::Unsupported { .. })));

    // Orientation check: flipped normal with Sense::Reversed succeeds; with Sense::Forward fails.
    let flipped_plane = SurfaceDef::plane(Point3::new(0.0, 0.0, 5.0), Vector3::new(0.0, 0.0, -1.0));
    let ok_flipped = replace_face(&bx, top, flipped_plane.clone(), Sense::Reversed)
        .expect("flipped normal with Reversed sense");
    assert_eq!(validate(&ok_flipped), Ok(()));
    assert!((volume(&ok_flipped) - 1000.0).abs() < 1e-9);

    let bad_flipped = replace_face(&bx, top, flipped_plane, Sense::Forward);
    assert!(matches!(bad_flipped, Err(KernelError::Degenerate { .. })));
}

#[test]
fn replace_face_tilts_cylinder_cap() {
    let cyl = make_cylinder(4.0, 10.0);
    let top = find_plane_face_by_normal(&cyl, Vector3::new(0.0, 0.0, 1.0));
    let tilted = SurfaceDef::plane(Point3::new(0.0, 0.0, 5.0), Vector3::new(-0.25, 0.0, 1.0));
    let replaced = replace_face(&cyl, top, tilted, Sense::Forward).expect("tilt cylinder cap");
    assert!(replaced.sweep.is_none());
    assert_eq!(validate(&replaced), Ok(()));
    let expected = PI * 16.0 * 10.0;
    let mesh =
        cadio_kernel::tessellate(&replaced, replaced.tolerance).expect("tessellate tilted cyl");
    let mesh_vol = cadio_kernel::mesh_volume(&mesh);
    assert!((mesh_vol - expected).abs() / expected < 1e-2);
}

#[test]
fn delete_faces_heals_through_hole_and_edge_chamfer() {
    // 1. Delete through-hole wall -> heals plate back to 1600.0 volume and 6 faces.
    let plate = make_box(20.0, 20.0, 4.0);
    let holed = cut_through_hole(&plate, Hole::at(0.0, 0.0, 2.0)).expect("holed");
    let hole_walls = find_cylinder_faces(&holed);
    let healed_plate = delete_faces(&holed, &hole_walls).expect("delete hole");
    assert!(healed_plate.sweep.is_none());
    assert_eq!(validate(&healed_plate), Ok(()));
    assert_eq!(healed_plate.face_count(), 6);
    assert!((volume(&healed_plate) - 1600.0).abs() < 1e-9);

    // 2. Delete edge chamfer -> restores exact 10x10x10 box (volume 1000, 6 faces, 8 vertices, 12 edges).
    let chamfered = make_chamfered_box();
    assert_eq!(chamfered.face_count(), 7);
    let chamfer_face = find_plane_face_by_normal(&chamfered, Vector3::new(1.0, 0.0, 1.0));
    let unchamfered = delete_faces(&chamfered, &[chamfer_face]).expect("delete chamfer");
    assert!(unchamfered.sweep.is_none());
    assert_eq!(validate(&unchamfered), Ok(()));
    assert_eq!(unchamfered.face_count(), 6);
    assert_eq!(unchamfered.vertices.len(), 8);
    assert_eq!(unchamfered.edges.len(), 12);
    assert!((volume(&unchamfered) - 1000.0).abs() < 1e-9);
}

#[test]
fn delete_faces_refuses_ambiguous_box_face_deletion() {
    let bx = make_box(10.0, 10.0, 10.0);
    let top = find_plane_face_by_normal(&bx, Vector3::new(0.0, 0.0, 1.0));
    let res = delete_faces(&bx, &[top]);
    assert!(matches!(res, Err(KernelError::Unsupported { .. })));
}

#[test]
fn delete_faces_corner_chamfer_restores_box() {
    // Build a 10x10x10 box [-5, 5]^3 with a 3-sided corner chamfer at (+5, +5, +5)
    // cut by the plane x + y + z = 12 (vertices at (5,5,2), (5,2,5), (2,5,5)).
    let bx = make_box(10.0, 10.0, 10.0);
    let corner_plane = SurfaceDef::plane(Point3::new(5.0, 5.0, 2.0), Vector3::new(1.0, 1.0, 1.0));
    let mut b = Builder::starting_at(100);
    let tol = bx.tolerance;

    // Build corner-chamfered box explicitly as a clean 7-face B-Rep:
    // 10 vertices, 15 edges, 7 faces.
    let v_pts = [
        Point3::new(-5.0, -5.0, -5.0), // 0
        Point3::new(5.0, -5.0, -5.0),  // 1
        Point3::new(5.0, 5.0, -5.0),   // 2
        Point3::new(-5.0, 5.0, -5.0),  // 3
        Point3::new(-5.0, -5.0, 5.0),  // 4
        Point3::new(5.0, -5.0, 5.0),   // 5
        Point3::new(-5.0, 5.0, 5.0),   // 6
        Point3::new(5.0, 5.0, 2.0),    // 7: (+X, +Y) cut
        Point3::new(5.0, 2.0, 5.0),    // 8: (+X, +Z) cut
        Point3::new(2.0, 5.0, 5.0),    // 9: (+Y, +Z) cut
    ];
    let vids: Vec<EntityId> = (0..10).map(|_| b.id()).collect();
    let vertices: Vec<cadio_model::Vertex> = vids
        .iter()
        .zip(v_pts.iter())
        .map(|(&id, &point)| cadio_model::Vertex {
            id,
            point,
            tolerance: tol,
        })
        .collect();

    let edge_pairs = [
        (0, 1), // 0: bot
        (1, 2), // 1: bot
        (2, 3), // 2: bot
        (3, 0), // 3: bot
        (0, 4), // 4: vert
        (1, 5), // 5: vert
        (2, 7), // 6: vert
        (3, 6), // 7: vert
        (4, 5), // 8: top
        (5, 8), // 9: top
        (8, 9), // 10: chamfer top
        (9, 6), // 11: top
        (6, 4), // 12: top
        (7, 8), // 13: chamfer +X
        (9, 7), // 14: chamfer +Y
    ];
    let mut curves = Vec::new();
    let mut edges = Vec::new();
    for &(i, j) in &edge_pairs {
        let cref = cadio_model::CurveRef(curves.len());
        curves.push(CurveDef::line(v_pts[i], v_pts[j]));
        edges.push(cadio_model::Edge {
            id: b.id(),
            curve: cref,
            vertices: [vids[i], vids[j]],
            tolerance: tol,
        });
    }

    let surfaces = vec![
        SurfaceDef::plane(Point3::new(0.0, 0.0, -5.0), Vector3::new(0.0, 0.0, -1.0)), // 0: -Z
        SurfaceDef::plane(Point3::new(0.0, 0.0, 5.0), Vector3::new(0.0, 0.0, 1.0)),   // 1: +Z
        SurfaceDef::plane(Point3::new(0.0, -5.0, 0.0), Vector3::new(0.0, -1.0, 0.0)), // 2: -Y
        SurfaceDef::plane(Point3::new(5.0, 0.0, 0.0), Vector3::new(1.0, 0.0, 0.0)),   // 3: +X
        SurfaceDef::plane(Point3::new(0.0, 5.0, 0.0), Vector3::new(0.0, 1.0, 0.0)),   // 4: +Y
        SurfaceDef::plane(Point3::new(-5.0, 0.0, 0.0), Vector3::new(-1.0, 0.0, 0.0)), // 5: -X
        corner_plane,                                                                 // 6: chamfer
    ];
    let face_defs: [(usize, &[(usize, Sense)]); 7] = [
        (
            0,
            &[
                (3, Sense::Reversed),
                (2, Sense::Reversed),
                (1, Sense::Reversed),
                (0, Sense::Reversed),
            ],
        ),
        (
            1,
            &[
                (8, Sense::Forward),
                (9, Sense::Forward),
                (10, Sense::Forward),
                (11, Sense::Forward),
                (12, Sense::Forward),
            ],
        ),
        (
            2,
            &[
                (0, Sense::Forward),
                (5, Sense::Forward),
                (8, Sense::Reversed),
                (4, Sense::Reversed),
            ],
        ),
        (
            3,
            &[
                (1, Sense::Forward),
                (6, Sense::Forward),
                (13, Sense::Forward),
                (9, Sense::Reversed),
                (5, Sense::Reversed),
            ],
        ),
        (
            4,
            &[
                (2, Sense::Forward),
                (7, Sense::Forward),
                (11, Sense::Reversed),
                (14, Sense::Forward),
                (6, Sense::Reversed),
            ],
        ),
        (
            5,
            &[
                (3, Sense::Forward),
                (4, Sense::Forward),
                (12, Sense::Reversed),
                (7, Sense::Reversed),
            ],
        ),
        (
            6,
            &[
                (13, Sense::Reversed),
                (14, Sense::Reversed),
                (10, Sense::Reversed),
            ],
        ),
    ];
    let faces: Vec<Face> = face_defs
        .iter()
        .map(|(sidx, coedges)| Face {
            id: b.id(),
            surface: cadio_model::SurfaceRef(*sidx),
            sense: Sense::Forward,
            loops: vec![Loop {
                coedges: coedges
                    .iter()
                    .map(|&(eidx, sense)| cadio_model::Coedge {
                        edge: edges[eidx].id,
                        sense,
                        pcurve: None,
                    })
                    .collect(),
                split: None,
                internal: false,
            }],
            domain: None,
            tolerance: tol,
        })
        .collect();
    let chamfer_id = faces[6].id;
    let mut chamfered = Body {
        id: b.id(),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell::new(faces)],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: tol,
    };
    cadio_kernel::pcurve::fill_pcurves(&mut chamfered);
    assert_eq!(validate(&chamfered), Ok(()));

    let restored = delete_faces(&chamfered, &[chamfer_id]).expect("delete corner chamfer");
    assert!(restored.sweep.is_none());
    assert_eq!(validate(&restored), Ok(()));
    assert_eq!(restored.face_count(), 6);
    assert_eq!(restored.vertices.len(), 8);
    assert_eq!(restored.edges.len(), 12);
    assert!((volume(&restored) - 1000.0).abs() < 1e-9);
}

#[test]
fn direct_operations_are_deterministic() {
    let bx = make_box(10.0, 10.0, 10.0);
    let top = find_plane_face_by_normal(&bx, Vector3::new(0.0, 0.0, 1.0));
    let a = offset_faces(&bx, &[top], 3.0).expect("offset a");
    let b = offset_faces(&bx, &[top], 3.0).expect("offset b");
    assert_eq!(a, b);
}

fn find_shared_edge(body: &Body, face_a: EntityId, face_b: EntityId) -> EntityId {
    let edges_of = |fid: EntityId| -> std::collections::BTreeSet<EntityId> {
        body.shells
            .iter()
            .flat_map(|s| &s.faces)
            .find(|f| f.id == fid)
            .into_iter()
            .flat_map(|f| &f.loops)
            .flat_map(|l| &l.coedges)
            .map(|c| c.edge)
            .collect()
    };
    let ea = edges_of(face_a);
    let eb = edges_of(face_b);
    *ea.intersection(&eb)
        .next()
        .expect("shared edge between faces")
}

#[test]
fn offset_faces_evolves_collapsed_chamfer_face_and_reintersects_neighbors() {
    let bx = make_box(20.0, 20.0, 10.0);
    let top_init = find_plane_face_by_normal(&bx, Vector3::new(0.0, 0.0, 1.0));
    let right_init = find_plane_face_by_normal(&bx, Vector3::new(1.0, 0.0, 0.0));
    let edge = find_shared_edge(&bx, top_init, right_init);
    let chamfered = cadio_kernel::blend::chamfer_edges(&bx, &[edge], 2.0, Tolerance::default())
        .expect("chamfer edge")
        .body;
    assert_eq!(chamfered.face_count(), 7);
    assert_eq!(validate(&chamfered), Ok(()));

    // Offset the top face inward by -3.0, which pushes past the 2.0 chamfer so the chamfer face
    // disappears and the top and right faces re-intersect cleanly.
    let top = find_plane_face_by_normal(&chamfered, Vector3::new(0.0, 0.0, 1.0));
    let evolved = offset_faces(&chamfered, &[top], -3.0).expect("offset evolves chamfer");
    assert_eq!(validate(&evolved), Ok(()));
    assert_eq!(evolved.face_count(), 6);
    assert!((volume(&evolved) - 20.0 * 20.0 * 7.0).abs() < 1e-6);
}

#[test]
fn changing_a_support_preserves_tangent_fillets_and_incidence() {
    let bx = make_box(20.0, 20.0, 10.0);
    let top_init = find_plane_face_by_normal(&bx, Vector3::new(0.0, 0.0, 1.0));
    let right_init = find_plane_face_by_normal(&bx, Vector3::new(1.0, 0.0, 0.0));
    let edge = find_shared_edge(&bx, top_init, right_init);
    let filleted = cadio_kernel::blend::fillet_edges(&bx, &[edge], 2.0, Tolerance::default())
        .expect("fillet edge")
        .body;
    assert_eq!(validate(&filleted), Ok(()));

    let top = find_plane_face_by_normal(&filleted, Vector3::new(0.0, 0.0, 1.0));
    let (offset_res, journal) =
        cadio_kernel::direct::offset_faces_journalled(&filleted, &[top], 4.0)
            .expect("offset filleted top");
    assert!(
        journal.is_empty(),
        "a temporary sharp corner leaked into {journal:?}"
    );
    assert_eq!(validate(&offset_res), Ok(()));
    let report = cadio_kernel::recognition::recognize_features(&offset_res, Tolerance::default())
        .expect("recognize after offset");
    assert_eq!(report.fillets.len(), 1);
    assert!((report.fillets[0].radius - 2.0).abs() < 1e-4);

    let (moved_res, journal) =
        cadio_kernel::direct::move_faces_journalled(&filleted, &[top], Vector3::new(0.0, 0.0, 3.0))
            .expect("move filleted top");
    assert!(journal.is_empty(), "{journal:?}");
    let replacement = SurfaceDef::plane(Point3::new(0., 0., 8.), Vector3::new(0., 0., 1.));
    let (replaced, journal) = cadio_kernel::direct::replace_face_journalled(
        &filleted,
        top,
        replacement.clone(),
        Sense::Forward,
    )
    .expect("replace filleted support");
    assert!(journal.is_empty(), "{journal:?}");
    assert_eq!(validate(&replaced), Ok(()));
    let expected = 20. * (20. * 13. - (4. - PI));
    assert!((volume(&replaced) - expected).abs() < 1e-8);
    assert!(replace_face(&filleted, top, replacement, Sense::Reversed).is_err());
    for result in [&offset_res, &moved_res, &replaced] {
        for edge in &filleted.edges {
            let mut owners = filleted.faces_of_edge(edge.id);
            let mut updated = result.faces_of_edge(edge.id);
            owners.sort();
            updated.sort();
            assert_eq!(owners, updated);
            let mut ends = edge.vertices;
            let mut current = result.edge(edge.id).unwrap().vertices;
            ends.sort();
            current.sort();
            assert_eq!(ends, current);
        }
    }
    assert_eq!(validate(&moved_res), Ok(()));
    let report_move =
        cadio_kernel::recognition::recognize_features(&moved_res, Tolerance::default())
            .expect("recognize after move");
    assert_eq!(report_move.fillets.len(), 1);
    assert!((report_move.fillets[0].radius - 2.0).abs() < 1e-4);
}

#[test]
fn an_opening_near_a_round_edge_uses_the_arc_instead_of_its_chord() {
    let (inner, outer) = (0.01, 1000.);
    let points = [
        (inner, 0.),
        (outer, 0.),
        (outer, 4.),
        (inner, 4.),
        (inner, 0.),
    ]
    .map(|(x, y)| Point2::new(x, y));
    let profile = Profile::from_segments(
        points
            .windows(2)
            .map(|w| Segment::Line {
                from: w[0],
                to: w[1],
            })
            .collect(),
    );
    let plane = Plane::new(
        Point3::new(0., 0., 0.),
        Vector3::new(0., -1., 0.),
        Vector3::new(1., 0., 0.),
    );
    let body = revolve(&profile, plane, cadio_model::Axis::Z, Tolerance::default()).unwrap();
    let bore=body.shells[0].faces.iter().find(|f|matches!(body.surface(f.surface),Some(SurfaceDef::Cylinder{radius,..}) if *radius==inner)).unwrap().id;
    let (s, c) = (PI / 512.).sin_cos();
    let moved = |web| {
        move_faces(
            &body,
            &[bore],
            Vector3::new(c, s, 0.) * (outer - inner - web),
        )
    };
    let result = moved(0.005).expect("positive web between samples");
    validate(&result).unwrap();
    assert!(moved(-0.005).is_err());
    assert!(moved(-1.).is_err());
}

#[test]
fn a_displaced_prism_rebuilds_in_its_sketch_frame() {
    use cadio_kernel::direct::{FaceChange, support_planes};
    let frame = Plane::new(
        Point3::new(12., -7., 8.),
        Vector3::new(0., 1., 1.),
        Vector3::new(1., 1., 0.),
    );
    let sweep = |width| {
        cadio_kernel::extrude_on(
            &Profile::rectangle(width, 12.),
            frame,
            Limit::offset(3.),
            Limit::offset(5.),
            Tolerance::default(),
        )
        .unwrap()
    };
    let body = sweep(20.);
    let side = support_planes(&body)
        .find(|(_, p)| p.normal.dot(frame.x_axis) > 0.99)
        .unwrap()
        .0;
    let delta = frame.x_axis * -2. + frame.y_axis() * 3.;
    let change = FaceChange::Move(delta);
    let (resized, journal) = change.apply(&sweep(24.), &[side, side]).unwrap();
    assert!(journal.is_empty());
    validate(&resized).unwrap();
    assert!((volume(&resized) - 22. * 12. * 8.).abs() < 1e-8);
    let centre = cadio_kernel::mass::centroid(&resized).unwrap();
    assert!(centre.distance(frame.point_at(-1., 0., 1.)) < 1e-8);
    assert!(change.apply(&sweep(2.), &[side]).is_err());
}

#[test]
fn a_cap_edit_does_not_collapse_half_turn_walls() {
    let slot = extrude(
        &Profile::slot(30., 10.),
        Limit::offset(3.),
        Limit::offset(3.),
        Tolerance::default(),
    )
    .unwrap();
    let top = find_plane_face_by_normal(&slot, Vector3::new(0., 0., 1.));
    let moved = offset_faces(&slot, &[top], 2.).unwrap();
    validate(&moved).unwrap();
    assert_eq!(moved.face_count(), slot.face_count());
    assert!((volume(&moved) - (200. + 25. * PI) * 8.).abs() < 1e-8);
    assert!(offset_faces(&slot, &[top], -6.).is_err());
}

fn make_nurbs_top_box() -> (Body, EntityId) {
    let bx = make_box(10.0, 10.0, 10.0);
    let top = find_plane_face_by_normal(&bx, Vector3::new(0.0, 0.0, 1.0));
    let mut control = Vec::new();
    for i in 0..3 {
        let x: f64 = match i {
            0 => -6.0,
            1 => 0.0,
            _ => 6.0,
        };
        let mut row = Vec::new();
        for j in 0..3 {
            let y: f64 = match j {
                0 => -6.0,
                1 => 0.0,
                _ => 6.0,
            };
            let z = 5.0 + 0.5 * (1.0 - (x / 6.0).powi(2)) * (1.0 - (y / 6.0).powi(2));
            row.push(Point3::new(x, y, z));
        }
        control.push(row);
    }
    let surface = NurbsSurface::new(
        2,
        2,
        control,
        vec![vec![1.0; 3]; 3],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("nurbs top patch");
    let body = replace_face(&bx, top, SurfaceDef::nurbs(surface), Sense::Forward)
        .expect("replace box top with nurbs");
    assert_eq!(validate(&body), Ok(()));
    (body, top)
}

#[test]
fn direct_operations_handle_toroidal_fillet_faces() {
    let cyl = make_cylinder(5.0, 10.0);
    let top_rim = cyl
        .edges
        .iter()
        .find(|edge| {
            matches!(
                cyl.curve(edge.curve),
                Some(CurveDef::Circle { centre, .. }) if centre.z > 0.0
            )
        })
        .map(|edge| edge.id)
        .expect("cylinder top rim");
    let filleted = cadio_kernel::blend::fillet_edges(&cyl, &[top_rim], 2.0, Tolerance::default())
        .expect("cylindrical rim fillet")
        .body;
    assert_eq!(validate(&filleted), Ok(()));
    let torus_faces: Vec<EntityId> = filleted
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .filter(|face| {
            matches!(
                filleted.surface(face.surface),
                Some(SurfaceDef::Torus { .. })
            )
        })
        .map(|face| face.id)
        .collect();
    assert_eq!(
        torus_faces.len(),
        1,
        "the rim fillet must contain one torus face"
    );
    let torus_face = torus_faces[0];
    let SurfaceDef::Torus { minor_radius, .. } = filleted
        .surface(filleted.face_by_id(torus_face.into()).unwrap().surface)
        .unwrap()
    else {
        unreachable!()
    };
    let minor_radius = *minor_radius;

    let top = find_plane_face_by_normal(&filleted, Vector3::new(0.0, 0.0, 1.0));
    let bottom = find_plane_face_by_normal(&filleted, Vector3::new(0.0, 0.0, -1.0));
    let cyl_faces = find_cylinder_faces(&filleted);
    assert_eq!(
        cyl_faces.len(),
        1,
        "the filleted cylinder keeps one lateral face"
    );

    let moved = move_faces(&filleted, &[top, torus_face], Vector3::new(0.0, 0.0, 1.0))
        .expect("move top and toroidal fillet together");
    assert_eq!(validate(&moved), Ok(()));
    let moved_bottom = move_faces(&filleted, &[bottom], Vector3::new(0.0, 0.0, -1.0))
        .expect("move bottom of filleted cylinder");
    assert_eq!(validate(&moved_bottom), Ok(()));

    let offset = offset_faces(&filleted, &[top, cyl_faces[0], torus_face], 0.2)
        .expect("offset filleted cylinder");
    assert_eq!(validate(&offset), Ok(()));
    let Some(SurfaceDef::Torus {
        minor_radius: offset_minor,
        ..
    }) = offset.surface(offset.face_by_id(torus_face.into()).unwrap().surface)
    else {
        unreachable!()
    };
    assert!((offset_minor - (minor_radius + 0.2)).abs() < 1e-9);
    assert!(offset_faces(&filleted, &[torus_face], -5.0).is_err());
}

#[test]
fn direct_operations_handle_nurbs_freeform_faces() {
    let (body, nurbs_face) = make_nurbs_top_box();
    let moved =
        move_faces(&body, &[nurbs_face], Vector3::new(0.0, 0.0, 1.0)).expect("move nurbs face");
    assert_eq!(validate(&moved), Ok(()));
    let offset = offset_faces(&body, &[nurbs_face], 0.2).expect("offset nurbs face");
    assert_eq!(validate(&offset), Ok(()));
}
