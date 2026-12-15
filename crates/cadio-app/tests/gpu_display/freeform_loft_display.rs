//! Display geometry, normals, seam filtering, and curved edge sampling for freeform/NURBS lofts.

use cadio_app::session::{Placement, display};
use cadio_kernel::loft::{LoftSection, loft_sections};
use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Edge, Face, Loop, Plane, Point3, Profile,
    Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};
use cadio_viewer::{SceneCurve, Vec3};

fn tapered_square_loft() -> Body {
    let sections = [
        LoftSection::new(
            Profile::rectangle(20.0, 20.0),
            Plane::new(
                Point3::new(0.0, 0.0, 0.0),
                Vector3::new(0.0, 0.0, 1.0),
                Vector3::new(1.0, 0.0, 0.0),
            ),
        ),
        LoftSection::new(
            Profile::rectangle(10.0, 10.0),
            Plane::new(
                Point3::new(0.0, 0.0, 15.0),
                Vector3::new(0.0, 0.0, 1.0),
                Vector3::new(1.0, 0.0, 0.0),
            ),
        ),
    ];
    loft_sections(&sections, Tolerance::for_scale(20.0)).expect("tapered square loft")
}

fn tapered_circle_loft() -> Body {
    let sections = [
        LoftSection::new(
            Profile::circle(10.0),
            Plane::new(
                Point3::new(0.0, 0.0, 0.0),
                Vector3::new(0.0, 0.0, 1.0),
                Vector3::new(1.0, 0.0, 0.0),
            ),
        ),
        LoftSection::new(
            Profile::circle(5.0),
            Plane::new(
                Point3::new(0.0, 0.0, 15.0),
                Vector3::new(0.0, 0.0, 1.0),
                Vector3::new(1.0, 0.0, 0.0),
            ),
        ),
    ];
    loft_sections(&sections, Tolerance::for_scale(20.0)).expect("tapered circle loft")
}

#[test]
fn tapered_square_loft_display_has_outward_triangles_side_normals_and_no_cap_radial_seams() {
    let body = tapered_square_loft();
    let entity = display::entity(&body, "loft_sq", true, Placement::default());

    assert!(entity.closed, "tapered square loft shell is closed");
    assert_eq!(entity.faces.len(), entity.face_normals.len());
    assert_eq!(entity.faces.len(), entity.face_owners.len());
    assert_eq!(entity.edges.len(), entity.edge_owners.len());
    assert!(
        !entity.faces.is_empty(),
        "freeform NURBS faces render via tessellation"
    );

    // The two planar ends are single quads. The spline walls are triangles.
    let center = Vec3::new(0.0, 0.0, 7.5);
    let mut saw_bottom = false;
    let mut saw_top = false;
    let mut side_dirs = [false; 4];
    for (ring, normal) in entity.faces.iter().zip(&entity.face_normals) {
        let cap = normal.z.abs() > 0.99;
        assert_eq!(ring.len(), if cap { 4 } else { 3 });
        let tri_normal = (ring[1] - ring[0])
            .cross(ring[2] - ring[0])
            .normalize()
            .expect("non-degenerate triangle");
        assert!(
            tri_normal.dot(*normal) > 0.999,
            "triangle winding {tri_normal:?} must agree with face_normal {normal:?}"
        );
        let centroid = (ring[0] + ring[1] + ring[2]) * (1.0 / 3.0);
        assert!(
            normal.dot(centroid - center) > 0.0,
            "face normal {normal:?} points inward at {centroid:?}"
        );
        if normal.z < -0.99 {
            saw_bottom = true;
        } else if normal.z > 0.99 {
            saw_top = true;
        } else {
            assert!(
                (*normal - Vec3::new(0.0, 0.0, 1.0)).length() > 0.2,
                "side wall normal must not be hardcoded (0,0,1): {normal:?}"
            );
            if normal.y < -0.5 {
                side_dirs[0] = true;
            } else if normal.x > 0.5 {
                side_dirs[1] = true;
            } else if normal.y > 0.5 {
                side_dirs[2] = true;
            } else if normal.x < -0.5 {
                side_dirs[3] = true;
            }
        }
    }
    assert!(saw_bottom && saw_top, "both caps present");
    assert_eq!(entity.faces.iter().filter(|r| r.len() == 4).count(), 2);
    assert!(
        side_dirs.iter().all(|seen| *seen),
        "all 4 side wall normals present: {side_dirs:?}"
    );

    // Zero radial seam edges on flat caps: no edge endpoint may lie at cap centres (0,0,0) or (0,0,15).
    for curve in &entity.edges {
        if let SceneCurve::Line { from, to } = curve {
            for pt in [*from, *to] {
                assert!(
                    pt.x.abs() > 1e-3 || pt.y.abs() > 1e-3,
                    "unexpected radial cap seam edge touching cap centre: {from:?} -> {to:?}"
                );
            }
        }
    }

    // All 4 sharp vertical corner creases must be present as edges spanning z=0..15.
    let expected_corners = [
        (Vec3::new(-10.0, -10.0, 0.0), Vec3::new(-5.0, -5.0, 15.0)),
        (Vec3::new(10.0, -10.0, 0.0), Vec3::new(5.0, -5.0, 15.0)),
        (Vec3::new(10.0, 10.0, 0.0), Vec3::new(5.0, 5.0, 15.0)),
        (Vec3::new(-10.0, 10.0, 0.0), Vec3::new(-5.0, 5.0, 15.0)),
    ];
    for (a, b) in expected_corners {
        let found = entity.edges.iter().any(|curve| match curve {
            SceneCurve::Line { from, to } => {
                ((*from - a).length() < 1e-3 && (*to - b).length() < 1e-3)
                    || ((*from - b).length() < 1e-3 && (*to - a).length() < 1e-3)
            }
            _ => false,
        });
        assert!(found, "missing sharp corner edge {a:?} <-> {b:?}");
    }
}

#[test]
fn rotated_placement_rotates_face_normals_consistently() {
    let body = tapered_square_loft();
    // 90 deg spin about Z, 90 deg tilt about X, translated to (10, 20, 30).
    let placement = Placement::from_degrees(10.0, 20.0, 30.0, 90.0, 90.0, 0.0);
    let entity = display::entity(&body, "loft_rot", true, placement);

    assert_eq!(entity.faces.len(), entity.face_normals.len());
    let placed_center = placement.apply(Point3::new(0.0, 0.0, 7.5));
    let center = Vec3::new(
        placed_center.x as f32,
        placed_center.y as f32,
        placed_center.z as f32,
    );

    for (ring, normal) in entity.faces.iter().zip(&entity.face_normals) {
        let tri_normal = (ring[1] - ring[0])
            .cross(ring[2] - ring[0])
            .normalize()
            .expect("non-degenerate triangle");
        assert!(
            tri_normal.dot(*normal) > 0.999,
            "rotated face_normal {normal:?} disagrees with rotated triangle normal {tri_normal:?}"
        );
        let centroid = (ring[0] + ring[1] + ring[2]) * (1.0 / 3.0);
        assert!(
            normal.dot(centroid - center) > 0.0,
            "rotated face_normal {normal:?} points inward at {centroid:?}"
        );
    }
}

#[test]
fn tapered_circle_loft_filters_smooth_seams_and_samples_nurbs_rims() {
    let body = tapered_circle_loft();
    let entity = display::entity(&body, "loft_circ", true, Placement::default());

    assert_eq!(entity.edges.len(), entity.edge_owners.len());
    // Smooth circular meridian seam and both cap radial seams should all be filtered out,
    // leaving only multi-segment chord lines along the z=0 (r=10) and z=15 (r=5) rims.
    assert!(
        entity.edges.len() >= 16,
        "NURBS circular rims must emit multi-segment chords, got {}",
        entity.edges.len()
    );
    for curve in &entity.edges {
        let SceneCurve::Line { from, to } = curve else {
            panic!("expected NURBS rim chord line, got {curve:?}");
        };
        assert!(
            (from.z - to.z).abs() < 1e-4,
            "smooth meridian/radial seam leaked into visible edges: {from:?} -> {to:?}"
        );
        let expected_r = if from.z < 1.0 { 10.0 } else { 5.0 };
        assert!(
            (from.x.hypot(from.y) - expected_r).abs() < 1e-2
                && (to.x.hypot(to.y) - expected_r).abs() < 1e-2,
            "chord endpoints must sit on rim radius {expected_r}: {from:?} -> {to:?}"
        );
    }
}

#[test]
fn cylinder_seam_edges_emit_multi_segment_chords() {
    let mut builder = Builder::new();
    let seam = CurveDef::CylinderSeam {
        first_origin: Point3::new(0.0, 0.0, 0.0),
        first_axis: Vector3::new(0.0, 0.0, 1.0),
        second_origin: Point3::new(0.0, 0.0, 0.0),
        second_axis: Vector3::new(1.0, 0.0, 0.0),
        radius: 5.0,
        branch: true,
        start: 0.0,
        span: std::f64::consts::PI,
    };
    let p0 = seam.point_at(0.0);
    let p1 = seam.point_at(1.0);
    let v0 = builder.id();
    let v1 = builder.id();
    let e0 = builder.id();
    let f0 = builder.id();
    let s0 = builder.id();
    let mut body = Body {
        kind: BodyKind::Solid,
        id: builder.id(),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: f0,
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![Coedge {
                        edge: e0,
                        sense: Sense::Forward,
                        pcurve: None,
                    }],
                }],
                domain: None,
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![Edge {
            id: e0,
            curve: CurveRef(0),
            vertices: [v0, v1],
            tolerance: Tolerance::default(),
        }],
        vertices: vec![
            Vertex {
                id: v0,
                point: p0,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: v1,
                point: p1,
                tolerance: Tolerance::default(),
            },
        ],
        surfaces: vec![SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 0.0, 1.0),
        }],
        curves: vec![seam],
        tolerance: Tolerance::default(),
    };
    body.tolerance = Tolerance::default();

    let entity = display::entity(&body, "seam_test", true, Placement::default());
    assert_eq!(entity.edges.len(), entity.edge_owners.len());
    assert!(
        entity.edges.len() > 4,
        "CylinderSeam must emit multi-segment chords, got {}",
        entity.edges.len()
    );
    let first = match entity.edges.first().unwrap() {
        SceneCurve::Line { from, .. } => *from,
        other => panic!("expected line segment, got {other:?}"),
    };
    let last = match entity.edges.last().unwrap() {
        SceneCurve::Line { to, .. } => *to,
        other => panic!("expected line segment, got {other:?}"),
    };
    assert!(
        (first - Vec3::new(p0.x as f32, p0.y as f32, p0.z as f32)).length() < 1e-4
            && (last - Vec3::new(p1.x as f32, p1.y as f32, p1.z as f32)).length() < 1e-4,
        "CylinderSeam chords must start at v0 and end at v1: {first:?} .. {last:?}"
    );
    let _ = s0;
}
