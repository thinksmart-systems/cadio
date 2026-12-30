//! Deterministic regression tests for adaptive chordal/angular NURBS tessellation,
//! bounded refinement, narrow-region isolation, rim warm-start, and solid closure parity.

#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use std::f64::consts::{PI, TAU};
use std::time::Instant;

use cadio_kernel::blend::fillet_edges;
use cadio_kernel::capability::Limit;
use cadio_kernel::{extrude, is_closed, mass, mesh_volume, revolve, tessellate};
use cadio_model::{
    Axis, Body, BodyKind, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, NurbsSurface,
    Plane, Point2, Point3, Profile, Segment, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance,
    Vector3, Vertex,
};

fn build_single_face_nurbs_sheet(surface: NurbsSurface) -> Body {
    let ([u0, u1], [v0, v1]) = surface.domain();
    let p00 = cadio_kernel::nurbs::evaluate(&surface, u0, v0).0;
    let p10 = cadio_kernel::nurbs::evaluate(&surface, u1, v0).0;
    let p11 = cadio_kernel::nurbs::evaluate(&surface, u1, v1).0;
    let p01 = cadio_kernel::nurbs::evaluate(&surface, u0, v1).0;

    let v00 = Vertex {
        id: EntityId::new(1),
        point: p00,
        tolerance: Tolerance::default(),
    };
    let v10 = Vertex {
        id: EntityId::new(2),
        point: p10,
        tolerance: Tolerance::default(),
    };
    let v11 = Vertex {
        id: EntityId::new(3),
        point: p11,
        tolerance: Tolerance::default(),
    };
    let v01 = Vertex {
        id: EntityId::new(4),
        point: p01,
        tolerance: Tolerance::default(),
    };

    let line = |a: Point3, b: Point3| CurveDef::Line {
        origin: a,
        direction: (Vector3::from(b) - Vector3::from(a))
            .normalized()
            .expect("non-zero edge"),
        length: a.distance(b),
    };

    let e0 = Edge {
        id: EntityId::new(10),
        curve: CurveRef(0),
        vertices: [v00.id, v10.id],
        tolerance: Tolerance::default(),
    };
    let e1 = Edge {
        id: EntityId::new(11),
        curve: CurveRef(1),
        vertices: [v10.id, v11.id],
        tolerance: Tolerance::default(),
    };
    let e2 = Edge {
        id: EntityId::new(12),
        curve: CurveRef(2),
        vertices: [v11.id, v01.id],
        tolerance: Tolerance::default(),
    };
    let e3 = Edge {
        id: EntityId::new(13),
        curve: CurveRef(3),
        vertices: [v01.id, v00.id],
        tolerance: Tolerance::default(),
    };

    Body {
        id: EntityId::new(100),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(20),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![
                        Coedge {
                            edge: e0.id,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e1.id,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e2.id,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e3.id,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                    ],
                }],
                domain: None,
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![e0, e1, e2, e3],
        vertices: vec![v00, v10, v11, v01],
        surfaces: vec![SurfaceDef::Nurbs(Box::new(surface))],
        curves: vec![
            line(p00, p10),
            line(p10, p11),
            line(p11, p01),
            line(p01, p00),
        ],
        tolerance: Tolerance::default(),
    }
}

#[test]
fn large_nearly_flat_nurbs_face_uses_minimal_triangle_count() {
    // 1000 x 1000 mm planar bicubic NURBS patch: previously bounding-box stepping
    // emitted ~80,000 triangles at default tolerance; adaptive chordal stepping uses minimal steps.
    let mut control = Vec::new();
    let mut weights = Vec::new();
    for i in 0..=3 {
        let x = 1000.0 * (i as f64 / 3.0);
        let mut row = Vec::new();
        let mut wrow = Vec::new();
        for j in 0..=3 {
            let y = 1000.0 * (j as f64 / 3.0);
            row.push(Point3::new(x, y, 0.0));
            wrow.push(1.0);
        }
        control.push(row);
        weights.push(wrow);
    }
    let surface = NurbsSurface::new(
        3,
        3,
        control,
        weights,
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
    )
    .expect("valid flat bicubic NURBS");

    let body = build_single_face_nurbs_sheet(surface);
    let mesh = tessellate(&body, Tolerance::default()).expect("flat NURBS meshes");
    assert!(
        !mesh.is_empty() && mesh.len() <= 32,
        "large flat NURBS face should use minimal triangles, got {}",
        mesh.len()
    );
}

#[test]
fn high_curvature_rational_nurbs_face_is_accurate_and_bounded() {
    // Exact rational quadratic quarter-cylinder (radius = 10.0, height = 20.0).
    let r = 10.0;
    let w = std::f64::consts::FRAC_1_SQRT_2;
    let surface = NurbsSurface::new(
        2,
        1,
        vec![
            vec![Point3::new(r, 0.0, 0.0), Point3::new(r, 0.0, 20.0)],
            vec![Point3::new(r, r, 0.0), Point3::new(r, r, 20.0)],
            vec![Point3::new(0.0, r, 0.0), Point3::new(0.0, r, 20.0)],
        ],
        vec![vec![1.0, 1.0], vec![w, w], vec![1.0, 1.0]],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("valid rational quarter-cylinder NURBS");

    let body = build_single_face_nurbs_sheet(surface);
    let tol = Tolerance::stated(1e-2, 0.1, 1e-4).expect("valid tolerance");
    let mesh = tessellate(&body, tol).expect("rational NURBS meshes");
    assert!(
        mesh.len() >= 16 && mesh.len() <= 512,
        "rational quarter-cylinder triangle count {} out of expected adaptive range [16, 512]",
        mesh.len()
    );

    // Every triangle vertex must lie on the cylinder x^2 + y^2 = r^2, and triangle centroids
    // must stay within chordal tolerance of the cylinder radius.
    for tri in &mesh {
        for p in [tri.a, tri.b, tri.c] {
            let rad = (p.x * p.x + p.y * p.y).sqrt();
            assert!(
                (rad - r).abs() < 1e-6,
                "vertex {p:?} off cylinder radius {r}: got {rad}"
            );
        }
        let mid = Point3::new(
            0.5 * (tri.a.x + tri.b.x),
            0.5 * (tri.a.y + tri.b.y),
            0.5 * (tri.a.z + tri.b.z),
        );
        let mid_rad = (mid.x * mid.x + mid.y * mid.y).sqrt();
        assert!(
            (r - mid_rad).abs() <= tol.linear() * 1.5,
            "edge midpoint chordal error {} exceeds tolerance {}",
            r - mid_rad,
            tol.linear()
        );
    }
}

#[test]
fn narrow_sliver_trimmed_rational_patch_completes_fast_and_bounded() {
    // High-aspect narrow trimmed rational patch (u in [0, 1], v in [0.495, 0.505])
    // on a curved rational NURBS surface with dense rim samples.
    let r = 25.0;
    let w = std::f64::consts::FRAC_1_SQRT_2;
    let surface = NurbsSurface::new(
        2,
        1,
        vec![
            vec![Point3::new(r, 0.0, 0.0), Point3::new(r, 0.0, 200.0)],
            vec![Point3::new(r, r, 0.0), Point3::new(r, r, 200.0)],
            vec![Point3::new(0.0, r, 0.0), Point3::new(0.0, r, 200.0)],
        ],
        vec![vec![1.0, 1.0], vec![w, w], vec![1.0, 1.0]],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("valid rational NURBS");

    // Trim to a narrow 1%-height sliver in v: v in [0.495, 0.505], u in [0.05, 0.95].
    let u0 = 0.05;
    let u1 = 0.95;
    let v0 = 0.495;
    let v1 = 0.505;
    let p00 = cadio_kernel::nurbs::evaluate(&surface, u0, v0).0;
    let p10 = cadio_kernel::nurbs::evaluate(&surface, u1, v0).0;
    let p11 = cadio_kernel::nurbs::evaluate(&surface, u1, v1).0;
    let p01 = cadio_kernel::nurbs::evaluate(&surface, u0, v1).0;

    let vtx = |id: u64, point: Point3| Vertex {
        id: EntityId::new(id),
        point,
        tolerance: Tolerance::default(),
    };
    let v00 = vtx(1, p00);
    let v10 = vtx(2, p10);
    let v11 = vtx(3, p11);
    let v01 = vtx(4, p01);

    let line = |a: Point3, b: Point3| CurveDef::Line {
        origin: a,
        direction: (Vector3::from(b) - Vector3::from(a))
            .normalized()
            .expect("non-zero edge"),
        length: a.distance(b),
    };
    let arc_curve = |v: f64, from: Point3, to: Point3, ccw: bool| {
        CurveDef::arc_between(
            Point3::new(0.0, 0.0, 200.0 * v),
            Vector3::new(0.0, 0.0, 1.0),
            r,
            from,
            to,
            ccw,
        )
    };

    let e0 = Edge {
        id: EntityId::new(10),
        curve: CurveRef(0),
        vertices: [v00.id, v10.id],
        tolerance: Tolerance::default(),
    };
    let e1 = Edge {
        id: EntityId::new(11),
        curve: CurveRef(1),
        vertices: [v10.id, v11.id],
        tolerance: Tolerance::default(),
    };
    let e2 = Edge {
        id: EntityId::new(12),
        curve: CurveRef(2),
        vertices: [v11.id, v01.id],
        tolerance: Tolerance::default(),
    };
    let e3 = Edge {
        id: EntityId::new(13),
        curve: CurveRef(3),
        vertices: [v01.id, v00.id],
        tolerance: Tolerance::default(),
    };

    let curves = vec![
        arc_curve(v0, p00, p10, true),
        line(p10, p11),
        arc_curve(v1, p11, p01, false),
        line(p01, p00),
    ];

    let body = Body {
        id: EntityId::new(101),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(20),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![
                        Coedge {
                            edge: e0.id,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e1.id,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e2.id,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e3.id,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                    ],
                }],
                domain: None,
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![e0, e1, e2, e3],
        vertices: vec![v00, v10, v11, v01],
        surfaces: vec![SurfaceDef::Nurbs(Box::new(surface))],
        curves,
        tolerance: Tolerance::default(),
    };

    let start = Instant::now();
    let mesh = tessellate(&body, Tolerance::default()).expect("narrow sliver meshes");
    let elapsed = start.elapsed();

    assert!(
        elapsed.as_secs_f64() < 1.0,
        "narrow sliver tessellation took {:?} (expected < 1s)",
        elapsed
    );
    assert!(
        !mesh.is_empty() && mesh.len() <= 2_048,
        "narrow sliver triangle count {} out of bounded range (0, 2048]",
        mesh.len()
    );
    for tri in &mesh {
        for p in [tri.a, tri.b, tri.c] {
            let rad = (p.x * p.x + p.y * p.y).sqrt();
            assert!(
                (rad - r).abs() <= 1e-4 && (98.9..=101.1).contains(&p.z),
                "narrow sliver vertex {p:?} escaped trimmed patch (r={rad}, z={})",
                p.z
            );
        }
    }
}

#[test]
fn fillet_cylinder_rim_r2_and_analytic_solids_preserve_closure_parity() {
    // 1. Fillet cylinder rim r2
    let cyl = extrude(
        &Profile::circle(5.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("cylinder");
    let top_rim = cyl
        .edges
        .iter()
        .find(|edge| {
            matches!(
                cyl.curve(edge.curve),
                Some(CurveDef::Circle { centre, .. }) if (centre.z - 5.0).abs() < 1e-5
            )
        })
        .expect("top rim")
        .id;
    let blended = fillet_edges(&cyl, &[top_rim], 2.0, Tolerance::default()).expect("fillet r2");
    let fillet_mesh = tessellate(&blended.body, Tolerance::default()).expect("fillet r2 mesh");
    assert!(
        is_closed(&fillet_mesh),
        "fillet-cylinder-rim-r2 must remain watertight"
    );
    assert!(
        fillet_mesh.len() < 8_000,
        "fillet-cylinder-rim-r2 triangle count {} exceeds 8,000",
        fillet_mesh.len()
    );
    let r = 2.0_f64;
    let rim_r = 5.0_f64;
    let v_sq = TAU * (rim_r - 0.5 * r) * r * r;
    let v_qcirc = TAU * (rim_r - r + (4.0 * r) / (3.0 * PI)) * (0.25 * PI * r * r);
    let exact_fillet = PI * 25.0 * 10.0 - (v_sq - v_qcirc);
    let rel_err = (mesh_volume(&fillet_mesh) - exact_fillet).abs() / exact_fillet;
    assert!(
        rel_err < 2.5e-4,
        "fillet-cylinder-rim-r2 volume rel_err={rel_err:.3e}"
    );

    // 2. Analytic revolved solid closure parity
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, -1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let ring = Profile::from_segments(vec![
        Segment::Line {
            from: Point2::new(2.0, 0.0),
            to: Point2::new(4.0, 0.0),
        },
        Segment::Line {
            from: Point2::new(4.0, 0.0),
            to: Point2::new(4.0, 3.0),
        },
        Segment::Line {
            from: Point2::new(4.0, 3.0),
            to: Point2::new(2.0, 3.0),
        },
        Segment::Line {
            from: Point2::new(2.0, 3.0),
            to: Point2::new(2.0, 0.0),
        },
    ]);
    let revolved = revolve(&ring, plane, Axis::Z, Tolerance::default()).expect("revolved tube");
    let rev_mesh = tessellate(&revolved, Tolerance::default()).expect("revolved mesh");
    assert!(is_closed(&rev_mesh), "revolved tube must remain watertight");
    let exact_rev = mass::volume(&revolved);
    assert!(
        (mesh_volume(&rev_mesh) - exact_rev).abs() / exact_rev < 2e-3,
        "revolved tube volume mismatch"
    );
}
