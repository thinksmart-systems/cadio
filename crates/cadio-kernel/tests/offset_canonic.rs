#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::heal::{HealOptions, heal_body};
use cadio_kernel::nurbs_ops::surface_to_canonic;
use cadio_kernel::shell::simplify_offset;
use cadio_kernel::surface_eval::SurfaceEval;
use cadio_kernel::tessellate::{is_closed, tessellate};
use cadio_kernel::validate::validate;
use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, Face, Loop, NurbsSurface,
    Point3, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

fn bilinear_plane_nurbs(origin: Point3, u_dir: Vector3, v_dir: Vector3) -> NurbsSurface {
    let p00 = origin;
    let p10 = origin + u_dir;
    let p01 = origin + v_dir;
    let p11 = origin + u_dir + v_dir;
    NurbsSurface::new(
        1,
        1,
        vec![vec![p00, p01], vec![p10, p11]],
        vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("valid plane nurbs")
}

fn quarter_cylinder_nurbs(radius: f64, height: f64) -> NurbsSurface {
    let w = std::f64::consts::FRAC_1_SQRT_2;
    let ring = |z: f64| {
        [
            Point3::new(radius, 0.0, z),
            Point3::new(radius, radius, z),
            Point3::new(0.0, radius, z),
        ]
    };
    NurbsSurface::new(
        2,
        1,
        vec![
            vec![ring(0.0)[0], ring(height)[0]],
            vec![ring(0.0)[1], ring(height)[1]],
            vec![ring(0.0)[2], ring(height)[2]],
        ],
        vec![vec![1.0, 1.0], vec![w, w], vec![1.0, 1.0]],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("valid cylinder nurbs")
}

fn quarter_cone_nurbs(r0: f64, z0: f64, r1: f64, z1: f64) -> NurbsSurface {
    let w = std::f64::consts::FRAC_1_SQRT_2;
    let p = |r: f64, z: f64| {
        [
            Point3::new(r, 0.0, z),
            Point3::new(r, r, z),
            Point3::new(0.0, r, z),
        ]
    };
    let a = p(r0, z0);
    let b = p(r1, z1);
    NurbsSurface::new(
        2,
        1,
        vec![vec![a[0], b[0]], vec![a[1], b[1]], vec![a[2], b[2]]],
        vec![vec![1.0, 1.0], vec![w, w], vec![1.0, 1.0]],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("valid cone nurbs")
}

fn octant_sphere_nurbs(radius: f64) -> NurbsSurface {
    let w_u = std::f64::consts::FRAC_1_SQRT_2;
    let phi = std::f64::consts::FRAC_PI_4;
    let w_v = (phi * 0.5).cos();
    let tan_half = (phi * 0.5).tan();
    let r = radius;
    let p = |x: f64, y: f64, z: f64| Point3::new(x, y, z);
    let (c, s) = (phi.cos(), phi.sin());
    NurbsSurface::new(
        2,
        2,
        vec![
            vec![
                p(r, 0.0, 0.0),
                p(r, 0.0, r * tan_half),
                p(r * c, 0.0, r * s),
            ],
            vec![p(r, r, 0.0), p(r, r, r * tan_half), p(r * c, r * c, r * s)],
            vec![
                p(0.0, r, 0.0),
                p(0.0, r, r * tan_half),
                p(0.0, r * c, r * s),
            ],
        ],
        vec![
            vec![1.0, w_v, 1.0],
            vec![w_u, w_u * w_v, w_u],
            vec![1.0, w_v, 1.0],
        ],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("valid sphere nurbs")
}

fn quarter_torus_nurbs(major: f64, minor: f64) -> NurbsSurface {
    let w = std::f64::consts::FRAC_1_SQRT_2;
    let r_vals = [major + minor, major + minor, major];
    let z_vals = [0.0, minor, minor];
    let mut control = vec![vec![Point3::default(); 3]; 3];
    let mut weights = vec![vec![1.0; 3]; 3];
    let wu = [1.0, w, 1.0];
    let wv = [1.0, w, 1.0];
    for i in 0..3 {
        for j in 0..3 {
            let rv = r_vals[j];
            let zv = z_vals[j];
            control[i][j] = match i {
                0 => Point3::new(rv, 0.0, zv),
                1 => Point3::new(rv, rv, zv),
                _ => Point3::new(0.0, rv, zv),
            };
            weights[i][j] = wu[i] * wv[j];
        }
    }
    NurbsSurface::new(
        2,
        2,
        control,
        weights,
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("valid torus nurbs")
}

fn single_face_body(kind: BodyKind, surface: SurfaceDef) -> Body {
    let mut b = Builder::new();
    let face = Face {
        id: b.id(),
        surface: SurfaceRef(0),
        sense: Sense::Forward,
        loops: Vec::new(),
        domain: None,
        tolerance: Tolerance::default(),
    };
    Body {
        id: b.id(),
        kind,
        shells: vec![Shell::new(vec![face])],
        vertices: Vec::new(),
        edges: Vec::new(),
        surfaces: vec![surface],
        curves: Vec::new(),
        tolerance: Tolerance::default(),
        sweep: None,
    }
}

#[test]
fn offset_surface_eval_derivatives_and_inversion() {
    let base_nurbs = quarter_cylinder_nurbs(5.0, 4.0);
    let base = SurfaceDef::nurbs(base_nurbs);
    let offset = SurfaceDef::offset(base, 1.25);

    let (u, v) = (0.37, 0.62);
    let sample = offset.eval(u, v);
    let h = 1e-6;
    let du_fd = (offset.eval(u + h, v).point - offset.eval(u - h, v).point) * (0.5 / h);
    let dv_fd = (offset.eval(u, v + h).point - offset.eval(u, v - h).point) * (0.5 / h);

    assert!((sample.du - du_fd).length() < 1e-6);
    assert!((sample.dv - dv_fd).length() < 1e-6);
    assert!((sample.normal.length() - 1.0).abs() < 1e-12);

    let inv = offset
        .invert(sample.point, None, 1e-7)
        .expect("invert on offset");
    let back = offset.eval(inv.0, inv.1).point;
    assert!(back.distance(sample.point) < 1e-8);
}

#[test]
fn offset_surface_validate_tessellate_and_mass() {
    let torus = SurfaceDef::torus(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        10.0,
        2.0,
    );
    let offset_torus = SurfaceDef::offset(torus, 0.5);
    let body = single_face_body(BodyKind::Solid, offset_torus);

    let mesh = tessellate(&body, Tolerance::default()).expect("tessellate offset torus");
    assert!(!mesh.is_empty());
    assert!(is_closed(&mesh), "offset torus mesh must be watertight");

    let expected_area = 4.0 * std::f64::consts::PI.powi(2) * 10.0 * 2.5;
    let expected_vol = 2.0 * std::f64::consts::PI.powi(2) * 10.0 * 2.5 * 2.5;
    let area = cadio_kernel::mass::area(&body);
    let vol = cadio_kernel::mass::volume(&body);
    assert!((area - expected_area).abs() / expected_area < 1e-2);
    assert!((vol - expected_vol).abs() / expected_vol < 1e-2);

    // Also verify validate on a trimmed planar offset face
    let plane = SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0));
    let off_plane = SurfaceDef::offset(plane, 3.0);
    let mut b2 = Builder::new();
    let p0 = Point3::new(0.0, 0.0, 3.0);
    let p1 = Point3::new(2.0, 0.0, 3.0);
    let p2 = Point3::new(0.0, 2.0, 3.0);
    let v0 = b2.id();
    let v1 = b2.id();
    let v2 = b2.id();
    let e0 = b2.id();
    let e1 = b2.id();
    let e2 = b2.id();
    let f_id = b2.id();
    let sheet = Body {
        id: b2.id(),
        kind: BodyKind::Sheet,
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
            Vertex {
                id: v2,
                point: p2,
                tolerance: Tolerance::default(),
            },
        ],
        curves: vec![
            CurveDef::line(p0, p1),
            CurveDef::line(p1, p2),
            CurveDef::line(p2, p0),
        ],
        edges: vec![
            Edge {
                id: e0,
                vertices: [v0, v1],
                curve: CurveRef(0),
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e1,
                vertices: [v1, v2],
                curve: CurveRef(1),
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e2,
                vertices: [v2, v0],
                curve: CurveRef(2),
                tolerance: Tolerance::default(),
            },
        ],
        surfaces: vec![off_plane],
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: f_id,
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    coedges: vec![
                        Coedge {
                            edge: e0,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e1,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e2,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                    ],
                    split: None,
                    internal: false,
                }],
                domain: Some(Domain::new(0.0, 2.0, 0.0, 2.0)),
                tolerance: Tolerance::default(),
            }],
        }],
        tolerance: Tolerance::default(),
        sweep: None,
    };
    assert!(validate(&sheet).is_ok());
}

#[test]
fn simplify_offset_collapses_canonical_and_keeps_nurbs() {
    let p = simplify_offset(
        &SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0)),
        2.0,
    );
    assert!(matches!(p, SurfaceDef::Plane { origin, .. } if (origin.z - 2.0).abs() < 1e-12));

    let c = simplify_offset(
        &SurfaceDef::cylinder(Point3::default(), Vector3::new(0.0, 0.0, 1.0), 3.0),
        1.5,
    );
    assert!(matches!(c, SurfaceDef::Cylinder { radius, .. } if (radius - 4.5).abs() < 1e-12));

    let s = simplify_offset(&SurfaceDef::sphere(Point3::default(), 5.0), -1.0);
    assert!(matches!(s, SurfaceDef::Sphere { radius, .. } if (radius - 4.0).abs() < 1e-12));

    let cone = simplify_offset(
        &SurfaceDef::cone(Point3::default(), Vector3::new(0.0, 0.0, 1.0), 1.0),
        1.0,
    );
    assert!(
        matches!(cone, SurfaceDef::Cone { apex, slope, .. } if (apex.z + std::f64::consts::SQRT_2).abs() < 1e-12 && (slope - 1.0).abs() < 1e-12)
    );

    let torus = simplify_offset(
        &SurfaceDef::torus(Point3::default(), Vector3::new(0.0, 0.0, 1.0), 10.0, 2.0),
        0.5,
    );
    assert!(
        matches!(torus, SurfaceDef::Torus { minor_radius, .. } if (minor_radius - 2.5).abs() < 1e-12)
    );

    let nested = simplify_offset(
        &SurfaceDef::offset(
            SurfaceDef::plane(Point3::default(), Vector3::new(0.0, 0.0, 1.0)),
            1.0,
        ),
        2.5,
    );
    assert!(matches!(nested, SurfaceDef::Plane { origin, .. } if (origin.z - 3.5).abs() < 1e-12));

    let nurbs = SurfaceDef::nurbs(quarter_cylinder_nurbs(2.0, 2.0));
    let kept = simplify_offset(&nurbs, 0.5);
    assert!(matches!(kept, SurfaceDef::Offset { .. }));
}

#[test]
fn surface_to_canonic_rejects_saddle_nurbs() {
    // Bilinear saddle z = x * y is genuinely non-canonical (Gaussian curvature < 0, non-constant).
    let saddle = NurbsSurface::new(
        1,
        1,
        vec![
            vec![Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 1.0, 0.0)],
            vec![Point3::new(1.0, 0.0, 0.0), Point3::new(1.0, 1.0, 1.0)],
        ],
        vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("valid saddle nurbs");
    assert!(surface_to_canonic(&saddle, 1e-4).is_none());
}

#[test]
fn offset_trimmed_wide_plane_and_non_unit_nurbs_preserve_domain_and_area() {
    // (i) Trimmed 10x10 Offset { base: Plane } (width > PI)
    let plane = SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, 1.0));
    let off_plane = SurfaceDef::offset(plane, 2.0);
    let mut b = Builder::new();
    let p0 = Point3::new(0.0, 0.0, 2.0);
    let p1 = Point3::new(10.0, 0.0, 2.0);
    let p2 = Point3::new(10.0, 10.0, 2.0);
    let p3 = Point3::new(0.0, 10.0, 2.0);
    let (v0, v1, v2, v3) = (b.id(), b.id(), b.id(), b.id());
    let (e0, e1, e2, e3) = (b.id(), b.id(), b.id(), b.id());
    let sheet = Body {
        id: b.id(),
        kind: BodyKind::Sheet,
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
            Vertex {
                id: v2,
                point: p2,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: v3,
                point: p3,
                tolerance: Tolerance::default(),
            },
        ],
        curves: vec![
            CurveDef::line(p0, p1),
            CurveDef::line(p1, p2),
            CurveDef::line(p2, p3),
            CurveDef::line(p3, p0),
        ],
        edges: vec![
            Edge {
                id: e0,
                vertices: [v0, v1],
                curve: CurveRef(0),
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e1,
                vertices: [v1, v2],
                curve: CurveRef(1),
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e2,
                vertices: [v2, v3],
                curve: CurveRef(2),
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e3,
                vertices: [v3, v0],
                curve: CurveRef(3),
                tolerance: Tolerance::default(),
            },
        ],
        surfaces: vec![off_plane],
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: b.id(),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    coedges: vec![
                        Coedge {
                            edge: e0,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e1,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e2,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e3,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                    ],
                    split: None,
                    internal: false,
                }],
                domain: Some(Domain::new(0.0, 10.0, 0.0, 10.0)),
                tolerance: Tolerance::default(),
            }],
        }],
        tolerance: Tolerance::default(),
        sweep: None,
    };
    let mesh = tessellate(&sheet, Tolerance::default()).expect("tessellate 10x10 offset plane");
    assert!(!mesh.is_empty());
    let area = cadio_kernel::mass::area(&sheet);
    assert!((area - 100.0).abs() < 1e-4, "expected 100.0, got {area}");

    // (ii) Offset { base: Nurbs } with face.domain == None and non-unit knot domain [0, 10] x [0, 5]
    let nurbs_rect = NurbsSurface::new(
        1,
        1,
        vec![
            vec![Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 5.0, 0.0)],
            vec![Point3::new(10.0, 0.0, 0.0), Point3::new(10.0, 5.0, 0.0)],
        ],
        vec![vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.0, 10.0, 10.0],
        vec![0.0, 0.0, 5.0, 5.0],
    )
    .expect("valid rect nurbs");
    let off_rect = single_face_body(
        BodyKind::Sheet,
        SurfaceDef::offset(SurfaceDef::nurbs(nurbs_rect), 1.5),
    );
    let rect_area = cadio_kernel::mass::area(&off_rect);
    assert!(
        (rect_area - 50.0).abs() < 1e-6,
        "expected 50.0, got {rect_area}"
    );
}

#[test]
fn heal_canonicalize_surfaces_preserves_inward_nurbs_orientation() {
    // Swap u and v on quarter_cylinder_nurbs so du x dv points inward (toward axis).
    let w = std::f64::consts::FRAC_1_SQRT_2;
    let r = 3.0;
    let h = 4.0;
    let inward_cyl = NurbsSurface::new(
        1,
        2,
        vec![
            vec![
                Point3::new(r, 0.0, 0.0),
                Point3::new(r, r, 0.0),
                Point3::new(0.0, r, 0.0),
            ],
            vec![
                Point3::new(r, 0.0, h),
                Point3::new(r, r, h),
                Point3::new(0.0, r, h),
            ],
        ],
        vec![vec![1.0, w, 1.0], vec![1.0, w, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("valid inward cylinder nurbs");
    let mut b = Builder::new();
    let p0 = Point3::new(r, 0.0, 0.0);
    let p1 = Point3::new(r, 0.0, h);
    let p2 = Point3::new(0.0, r, h);
    let p3 = Point3::new(0.0, r, 0.0);
    let (v0, v1, v2, v3) = (b.id(), b.id(), b.id(), b.id());
    let (e0, e1, e2, e3) = (b.id(), b.id(), b.id(), b.id());
    let body = Body {
        id: b.id(),
        kind: BodyKind::Sheet,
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
            Vertex {
                id: v2,
                point: p2,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: v3,
                point: p3,
                tolerance: Tolerance::default(),
            },
        ],
        curves: vec![
            CurveDef::line(p0, p1),
            CurveDef::Circle {
                centre: Point3::new(0.0, 0.0, h),
                normal: Vector3::new(0.0, 0.0, 1.0),
                radius: r,
                start: 0.0,
                span: std::f64::consts::FRAC_PI_2,
            },
            CurveDef::line(p2, p3),
            CurveDef::Circle {
                centre: Point3::new(0.0, 0.0, 0.0),
                normal: Vector3::new(0.0, 0.0, 1.0),
                radius: r,
                start: std::f64::consts::FRAC_PI_2,
                span: -std::f64::consts::FRAC_PI_2,
            },
        ],
        edges: vec![
            Edge {
                id: e0,
                vertices: [v0, v1],
                curve: CurveRef(0),
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e1,
                vertices: [v1, v2],
                curve: CurveRef(1),
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e2,
                vertices: [v2, v3],
                curve: CurveRef(2),
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e3,
                vertices: [v3, v0],
                curve: CurveRef(3),
                tolerance: Tolerance::default(),
            },
        ],
        surfaces: vec![SurfaceDef::nurbs(inward_cyl)],
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: b.id(),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    coedges: vec![
                        Coedge {
                            edge: e0,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e1,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e2,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e3,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                    ],
                    split: None,
                    internal: false,
                }],
                domain: None,
                tolerance: Tolerance::default(),
            }],
        }],
        tolerance: Tolerance::default(),
        sweep: None,
    };
    let (healed, report) = heal_body(
        &body,
        HealOptions {
            canonicalize_surfaces: true,
            fix_orientation: false,
            ..HealOptions::default()
        },
    )
    .expect("canonicalize inward cylinder");
    assert!(matches!(healed.surfaces[0], SurfaceDef::Cylinder { .. }));
    assert_eq!(healed.shells[0].faces[0].sense, Sense::Reversed);
    assert_eq!(report.flipped_faces, 1);
}

#[test]
fn surface_to_canonic_detects_all_five_analytic_types() {
    let tol = 1e-5;

    let plane = surface_to_canonic(
        &bilinear_plane_nurbs(
            Point3::new(1.0, 2.0, 3.0),
            Vector3::new(4.0, 0.0, 0.0),
            Vector3::new(0.0, 5.0, 0.0),
        ),
        tol,
    )
    .expect("plane");
    assert!(matches!(plane, SurfaceDef::Plane { .. }));

    let cyl = surface_to_canonic(&quarter_cylinder_nurbs(3.5, 4.0), tol).expect("cylinder");
    assert!(matches!(cyl, SurfaceDef::Cylinder { radius, .. } if (radius - 3.5).abs() < 1e-4));

    let cone = surface_to_canonic(&quarter_cone_nurbs(2.0, 4.0, 4.0, 8.0), tol).expect("cone");
    assert!(matches!(cone, SurfaceDef::Cone { slope, .. } if (slope - 0.5).abs() < 1e-3));

    let sphere = surface_to_canonic(&octant_sphere_nurbs(6.0), tol).expect("sphere");
    assert!(matches!(sphere, SurfaceDef::Sphere { radius, .. } if (radius - 6.0).abs() < 1e-3));

    let torus = surface_to_canonic(&quarter_torus_nurbs(10.0, 2.5), tol).expect("torus");
    assert!(matches!(
        torus,
        SurfaceDef::Torus {
            major_radius,
            minor_radius,
            ..
        } if (major_radius - 10.0).abs() < 1e-2 && (minor_radius - 2.5).abs() < 1e-2
    ));
}

#[test]
fn heal_body_with_canonicalize_surfaces_converts_nurbs_plane() {
    let nurbs = bilinear_plane_nurbs(
        Point3::new(0.0, 0.0, 1.0),
        Vector3::new(2.0, 0.0, 0.0),
        Vector3::new(0.0, 2.0, 0.0),
    );
    let body = single_face_body(BodyKind::Sheet, SurfaceDef::nurbs(nurbs));

    let (healed_default, _) = heal_body(&body, HealOptions::default()).expect("default heal");
    assert!(matches!(healed_default.surfaces[0], SurfaceDef::Nurbs(_)));

    let (healed_canonic, report) = heal_body(
        &body,
        HealOptions {
            canonicalize_surfaces: true,
            ..HealOptions::default()
        },
    )
    .expect("canonicalizing heal");
    assert!(matches!(
        healed_canonic.surfaces[0],
        SurfaceDef::Plane { .. }
    ));
    assert!(report.notes.iter().any(|n| n.contains("canonicalized")));
}
