//! Integration tests for `blend.rs` `parting` pipeline, non-orthogonal & mixed 3-edge corners,
//! curved-curved rolling-ball NURBS blends, mid-face / transverse termination, and structured
//! refusal diagnostics.

#![allow(clippy::expect_used, reason = "test fixtures")]
use cadio_kernel::blend::{chamfer_edges, fillet_edges, fillet_faces};
use cadio_kernel::capability::Limit;
use cadio_kernel::{KernelError, extrude, mass, tessellate, validate};
use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, CurveRef, Edge, EntityId, Face, Loop, Point2, Point3,
    Profile, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

fn corner(body: &Body, x: f64, y: f64, z: f64) -> EntityId {
    let target = Point3::new(x, y, z);
    body.vertices
        .iter()
        .min_by(|a, b| {
            a.point
                .distance(target)
                .total_cmp(&b.point.distance(target))
        })
        .map(|v| v.id)
        .expect("a corner")
}

fn edge_between(body: &Body, a: EntityId, b: EntityId) -> EntityId {
    body.edges
        .iter()
        .find(|e| e.vertices == [a, b] || e.vertices == [b, a])
        .map(|e| e.id)
        .expect("an edge between corners")
}

#[test]
fn non_orthogonal_all_convex_three_edge_corner_fillet() {
    // Trapezoidal prism: oblique side wall at 45 degrees (`x = 10` at `y = -5`, `x = 15` at `y = 5`).
    let pts = [
        Point2::new(-10.0, -5.0),
        Point2::new(10.0, -5.0),
        Point2::new(15.0, 5.0),
        Point2::new(-10.0, 5.0),
    ];
    let mut body = extrude(
        &Profile::polyline(&pts).expect("trapezoid"),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("trapezoidal prism");
    body.sweep = None;
    let base_vol = mass::volume(&body);

    let v = corner(&body, 15.0, 5.0, 5.0);
    let e_vert = edge_between(&body, v, corner(&body, 15.0, 5.0, -5.0));
    let e_top = edge_between(&body, v, corner(&body, -10.0, 5.0, 5.0));
    let e_oblique = edge_between(&body, v, corner(&body, 10.0, -5.0, 5.0));

    let blended = fillet_edges(
        &body,
        &[e_vert, e_top, e_oblique],
        1.5,
        Tolerance::default(),
    )
    .expect("non-orthogonal all-convex 3-edge corner fillet");
    validate::validate(&blended.body).expect("valid topology");

    let spheres: Vec<&Face> = blended
        .body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|f| {
            matches!(
                blended.body.surface(f.surface),
                Some(SurfaceDef::Sphere { .. })
            )
        })
        .collect();
    assert_eq!(spheres.len(), 1, "one exact spherical corner patch");
    assert_eq!(spheres[0].sense, Sense::Forward);

    let vol = mass::volume(&blended.body);
    assert!(
        vol < base_vol && vol > base_vol * 0.9,
        "volume {vol} vs {base_vol}"
    );

    let mesh = tessellate::tessellate(&blended.body, blended.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&mesh),
        "non-orthogonal corner mesh is closed"
    );
}

#[test]
fn mixed_convex_concave_three_edge_corner_fillet_validates_and_closes() {
    // L-bracket at `(0, 0, 5)`: 1 concave vertical edge + 2 convex horizontal edges.
    let pts = [
        Point2::new(-10.0, 0.0),
        Point2::new(0.0, 0.0),
        Point2::new(0.0, -10.0),
        Point2::new(10.0, -10.0),
        Point2::new(10.0, 10.0),
        Point2::new(-10.0, 10.0),
    ];
    let mut body = extrude(
        &Profile::polyline(&pts).expect("L"),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("L-bracket");
    body.sweep = None;

    let v = corner(&body, 0.0, 0.0, 5.0);
    let e_vert = edge_between(&body, corner(&body, 0.0, 0.0, -5.0), v);
    let e_x = edge_between(&body, v, corner(&body, -10.0, 0.0, 5.0));
    let e_y = edge_between(&body, v, corner(&body, 0.0, -10.0, 5.0));

    let blended = fillet_edges(&body, &[e_vert, e_x, e_y], 1.5, Tolerance::default())
        .expect("mixed 3-edge corner fillet");
    validate::validate(&blended.body).expect("valid mixed corner topology");

    let nurbs_patches: Vec<&Face> = blended
        .body
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .filter(|f| matches!(blended.body.surface(f.surface), Some(SurfaceDef::Nurbs(_))))
        .collect();
    assert!(
        !nurbs_patches.is_empty(),
        "at least one NURBS setback corner patch"
    );

    let mesh = tessellate::tessellate(&blended.body, blended.body.tolerance).expect("mesh");
    assert!(tessellate::is_closed(&mesh), "mixed corner mesh is closed");
    let mesh_vol = tessellate::mesh_volume(&mesh);
    assert!(
        (mesh_vol - 2994.5).abs() < 5.0,
        "mixed corner mesh volume {mesh_vol} near expected ~2994.5"
    );

    // Permuted input edge order must produce the exact same valid, closed, outward-oriented result.
    let blended_perm = fillet_edges(&body, &[e_x, e_y, e_vert], 1.5, Tolerance::default())
        .expect("mixed 3-edge corner fillet (permuted)");
    validate::validate(&blended_perm.body).expect("valid permuted mixed corner topology");
    let mesh_perm =
        tessellate::tessellate(&blended_perm.body, blended_perm.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&mesh_perm),
        "permuted mixed corner mesh is closed"
    );
    let mesh_vol_perm = tessellate::mesh_volume(&mesh_perm);
    assert!(
        (mesh_vol_perm - mesh_vol).abs() < 1e-3,
        "permuted mixed corner volume {mesh_vol_perm} vs {mesh_vol}"
    );
}

#[test]
fn curved_curved_rolling_ball_nurbs_blend_and_parting() {
    use cadio_model::{Builder, Domain};
    use std::f64::consts::TAU;

    let tol = Tolerance::for_scale(15.0);
    let radius = 6.0;
    let tilt = 15.0_f64.to_radians();
    let (sin_t, cos_t) = tilt.sin_cos();
    let plane_normal = Vector3::new(0.0, -sin_t, cos_t);
    let plane_origin = Point3::new(0.0, 0.0, 5.0);
    let z_bottom = -5.0;
    let major = radius / cos_t;
    let x_axis = Vector3::new(0.0, cos_t, sin_t);

    let mut b = Builder::starting_at(1);
    let v_bot = b.id();
    let v_top = b.id();
    let p_bot = Point3::new(radius, 0.0, z_bottom);
    let p_top = Point3::new(radius, 0.0, 5.0);
    let e_bot = b.id();
    let e_top = b.id();
    let e_seam = b.id();

    let c_bot = CurveDef::Circle {
        centre: Point3::new(0.0, 0.0, z_bottom),
        normal: Vector3::new(0.0, 0.0, 1.0),
        radius,
        start: 0.0,
        span: TAU,
    };
    let c_top_ellipse = CurveDef::Ellipse {
        centre: plane_origin,
        normal: plane_normal,
        x_axis,
        major,
        minor: radius,
        start: -std::f64::consts::FRAC_PI_2,
        span: TAU,
    };
    // Fit as `CurveDef::Nurbs` so `fillet_faces` routes through `rolling_ball_nurbs_blend` + `parting`
    let c_top = CurveDef::Nurbs(
        cadio_kernel::nurbs_ops::fit_cubic_curve(|t| c_top_ellipse.point_at(t), 1e-7, 256)
            .expect("fit cubic NURBS rim"),
    );
    let c_seam = CurveDef::line(p_bot, p_top);

    let s_bot = SurfaceDef::plane(
        Point3::new(0.0, 0.0, z_bottom),
        Vector3::new(0.0, 0.0, -1.0),
    );
    let s_wall = SurfaceDef::cylinder(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        radius,
    );
    let s_top = SurfaceDef::plane(plane_origin, plane_normal);

    let f_bot = Face {
        id: b.id(),
        surface: SurfaceRef(0),
        sense: Sense::Forward,
        loops: vec![Loop {
            coedges: vec![Coedge {
                edge: e_bot,
                sense: Sense::Reversed,
                pcurve: None,
            }],
            split: None,
            internal: false,
        }],
        domain: None,
        tolerance: tol,
    };
    let f_wall = Face {
        id: b.id(),
        surface: SurfaceRef(1),
        sense: Sense::Forward,
        loops: vec![Loop {
            coedges: vec![
                Coedge {
                    edge: e_bot,
                    sense: Sense::Forward,
                    pcurve: None,
                },
                Coedge {
                    edge: e_seam,
                    sense: Sense::Forward,
                    pcurve: None,
                },
                Coedge {
                    edge: e_top,
                    sense: Sense::Reversed,
                    pcurve: None,
                },
                Coedge {
                    edge: e_seam,
                    sense: Sense::Reversed,
                    pcurve: None,
                },
            ],
            split: None,
            internal: false,
        }],
        domain: Some(Domain::new(0.0, TAU, z_bottom, 5.0 + radius * tilt.tan())),
        tolerance: tol,
    };
    let f_top = Face {
        id: b.id(),
        surface: SurfaceRef(2),
        sense: Sense::Forward,
        loops: vec![Loop {
            coedges: vec![Coedge {
                edge: e_top,
                sense: Sense::Forward,
                pcurve: None,
            }],
            split: None,
            internal: false,
        }],
        domain: None,
        tolerance: tol,
    };
    let mut nurbs_body = Body {
        id: b.id(),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![f_bot, f_wall.clone(), f_top.clone()],
        }],
        edges: vec![
            Edge {
                id: e_bot,
                curve: CurveRef(0),
                vertices: [v_bot, v_bot],
                tolerance: tol,
            },
            Edge {
                id: e_top,
                curve: CurveRef(1),
                vertices: [v_top, v_top],
                tolerance: tol,
            },
            Edge {
                id: e_seam,
                curve: CurveRef(2),
                vertices: [v_bot, v_top],
                tolerance: tol,
            },
        ],
        vertices: vec![
            Vertex {
                id: v_bot,
                point: p_bot,
                tolerance: tol,
            },
            Vertex {
                id: v_top,
                point: p_top,
                tolerance: tol,
            },
        ],
        surfaces: vec![s_bot, s_wall, s_top],
        curves: vec![c_bot, c_top, c_seam],
        tolerance: tol,
    };
    cadio_kernel::pcurve::fill_pcurves(&mut nurbs_body);
    validate::validate(&nurbs_body).expect("NURBS rim body valid");

    let filleted = fillet_faces(&nurbs_body, f_wall.id, f_top.id, 1.0, tol)
        .expect("rolling-ball NURBS + parting fillet");
    validate::validate(&filleted.body).expect("filleted NURBS body valid");
    assert!(
        filleted
            .body
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .any(|f| matches!(filleted.body.surface(f.surface), Some(SurfaceDef::Nurbs(_)))),
        "rolling-ball NURBS ribbon face emitted"
    );

    let mesh = tessellate::tessellate(&filleted.body, filleted.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&mesh),
        "rolling-ball NURBS fillet mesh is closed"
    );
    let mesh_vol = tessellate::mesh_volume(&mesh);
    assert!(
        mesh_vol < mass::volume(&nurbs_body) && mesh_vol > mass::volume(&nurbs_body) * 0.9,
        "rolling-ball NURBS fillet mesh volume {mesh_vol} vs {}",
        mass::volume(&nurbs_body)
    );
}

#[test]
fn transverse_oblique_end_face_and_mid_face_setback_termination() {
    // 1. Transverse oblique end-face termination on a trapezoidal prism
    let pts = [
        Point2::new(-10.0, -5.0),
        Point2::new(10.0, -5.0),
        Point2::new(15.0, 5.0),
        Point2::new(-10.0, 5.0),
    ];
    let mut prism = extrude(
        &Profile::polyline(&pts).expect("trapezoid"),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("prism");
    prism.sweep = None;

    // Top-right edge runs into the oblique x-y wall at (15, 5, 5)
    let e_top = edge_between(
        &prism,
        corner(&prism, -10.0, 5.0, 5.0),
        corner(&prism, 15.0, 5.0, 5.0),
    );
    let oblique_fillet = fillet_edges(&prism, &[e_top], 1.5, Tolerance::default())
        .expect("transverse oblique end-face fillet");
    validate::validate(&oblique_fillet.body).expect("oblique end-face fillet valid");
    let mesh1 =
        tessellate::tessellate(&oblique_fillet.body, oblique_fillet.body.tolerance).expect("mesh");
    assert!(
        tessellate::is_closed(&mesh1),
        "oblique end-face mesh is closed"
    );

    // 2. Mid-face termination: box [0,20] x [0,10] x [0,10] with one top edge split at x = 10
    let tol = Tolerance::for_scale(15.0);
    let v000 = Point3::new(0.0, 0.0, 0.0);
    let v200 = Point3::new(20.0, 0.0, 0.0);
    let v210 = Point3::new(20.0, 10.0, 0.0);
    let v010 = Point3::new(0.0, 10.0, 0.0);
    let v001 = Point3::new(0.0, 0.0, 10.0);
    let vm01 = Point3::new(10.0, 0.0, 10.0);
    let v201 = Point3::new(20.0, 0.0, 10.0);
    let v211 = Point3::new(20.0, 10.0, 10.0);
    let v011 = Point3::new(0.0, 10.0, 10.0);

    let pts_v = [v000, v200, v210, v010, v001, vm01, v201, v211, v011];
    let vertices: Vec<Vertex> = pts_v
        .iter()
        .enumerate()
        .map(|(i, &p)| Vertex {
            id: EntityId::new((i + 1) as u64),
            point: p,
            tolerance: tol,
        })
        .collect();
    let mut curves = Vec::new();
    let mut edges = Vec::new();
    let mut mk_edge = |id: u64, a: usize, b: usize| {
        let cref = CurveRef(curves.len());
        curves.push(CurveDef::line(pts_v[a - 1], pts_v[b - 1]));
        edges.push(Edge {
            id: EntityId::new(id),
            curve: cref,
            vertices: [EntityId::new(a as u64), EntityId::new(b as u64)],
            tolerance: tol,
        });
    };
    mk_edge(10, 1, 2); // bottom y=0
    mk_edge(11, 2, 3); // bottom x=20
    mk_edge(12, 3, 4); // bottom y=10
    mk_edge(13, 4, 1); // bottom x=0
    mk_edge(14, 1, 5); // vert (0,0)
    mk_edge(15, 2, 7); // vert (20,0)
    mk_edge(16, 3, 8); // vert (20,10)
    mk_edge(17, 4, 9); // vert (0,10)
    mk_edge(18, 5, 6); // top y=0 left half (0..10) -> to fillet
    mk_edge(19, 6, 7); // top y=0 right half (10..20) -> unblended
    mk_edge(20, 7, 8); // top x=20
    mk_edge(21, 8, 9); // top y=10
    mk_edge(22, 9, 5); // top x=0

    let surfaces = vec![
        SurfaceDef::plane(v000, Vector3::new(0.0, 0.0, -1.0)), // 0: bottom
        SurfaceDef::plane(v001, Vector3::new(0.0, 0.0, 1.0)),  // 1: top
        SurfaceDef::plane(v000, Vector3::new(0.0, -1.0, 0.0)), // 2: front y=0
        SurfaceDef::plane(v200, Vector3::new(1.0, 0.0, 0.0)),  // 3: right x=20
        SurfaceDef::plane(v010, Vector3::new(0.0, 1.0, 0.0)),  // 4: back y=10
        SurfaceDef::plane(v000, Vector3::new(-1.0, 0.0, 0.0)), // 5: left x=0
    ];
    let mk_loop = |pairs: &[(u64, Sense)]| Loop {
        coedges: pairs
            .iter()
            .map(|&(e, s)| Coedge {
                edge: EntityId::new(e),
                sense: s,
                pcurve: None,
            })
            .collect(),
        split: None,
        internal: false,
    };
    let faces = vec![
        Face {
            id: EntityId::new(30),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![mk_loop(&[
                (10, Sense::Reversed),
                (13, Sense::Reversed),
                (12, Sense::Reversed),
                (11, Sense::Reversed),
            ])],
            domain: None,
            tolerance: tol,
        },
        Face {
            id: EntityId::new(31),
            surface: SurfaceRef(1),
            sense: Sense::Forward,
            loops: vec![mk_loop(&[
                (18, Sense::Forward),
                (19, Sense::Forward),
                (20, Sense::Forward),
                (21, Sense::Forward),
                (22, Sense::Forward),
            ])],
            domain: None,
            tolerance: tol,
        },
        Face {
            id: EntityId::new(32),
            surface: SurfaceRef(2),
            sense: Sense::Forward,
            loops: vec![mk_loop(&[
                (10, Sense::Forward),
                (15, Sense::Forward),
                (19, Sense::Reversed),
                (18, Sense::Reversed),
                (14, Sense::Reversed),
            ])],
            domain: None,
            tolerance: tol,
        },
        Face {
            id: EntityId::new(33),
            surface: SurfaceRef(3),
            sense: Sense::Forward,
            loops: vec![mk_loop(&[
                (11, Sense::Forward),
                (16, Sense::Forward),
                (20, Sense::Reversed),
                (15, Sense::Reversed),
            ])],
            domain: None,
            tolerance: tol,
        },
        Face {
            id: EntityId::new(34),
            surface: SurfaceRef(4),
            sense: Sense::Forward,
            loops: vec![mk_loop(&[
                (12, Sense::Forward),
                (17, Sense::Forward),
                (21, Sense::Reversed),
                (16, Sense::Reversed),
            ])],
            domain: None,
            tolerance: tol,
        },
        Face {
            id: EntityId::new(35),
            surface: SurfaceRef(5),
            sense: Sense::Forward,
            loops: vec![mk_loop(&[
                (13, Sense::Forward),
                (14, Sense::Forward),
                (22, Sense::Reversed),
                (17, Sense::Reversed),
            ])],
            domain: None,
            tolerance: tol,
        },
    ];
    let mut split_box = Body {
        id: EntityId::new(1),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell::new(faces)],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: tol,
    };
    cadio_kernel::pcurve::fill_pcurves(&mut split_box);
    validate::validate(&split_box).expect("split_box valid");

    let mid_fillet = fillet_edges(&split_box, &[EntityId::new(18)], 2.0, tol)
        .expect("mid-face setback cap fillet");
    validate::validate(&mid_fillet.body).expect("mid-face cap fillet valid");
    let expected_vol = 2000.0 - 10.0 * 4.0 * (1.0 - std::f64::consts::PI / 4.0);
    let actual_vol = mass::volume(&mid_fillet.body);
    assert!(
        (actual_vol - expected_vol).abs() < 1e-5,
        "mid-face cap volume {actual_vol} vs {expected_vol}"
    );
    let mesh2 = tessellate::tessellate(&mid_fillet.body, mid_fillet.body.tolerance).expect("mesh");
    assert!(tessellate::is_closed(&mesh2), "mid-face cap mesh is closed");
}

#[test]
fn structured_refusal_diagnostics_name_entity_and_reason() {
    let pts = [
        Point2::new(-5.0, -5.0),
        Point2::new(5.0, -5.0),
        Point2::new(5.0, 5.0),
        Point2::new(-5.0, 5.0),
    ];
    let mut body = extrude(
        &Profile::polyline(&pts).expect("box"),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("box");
    body.sweep = None;

    // 1. Radius overflow (setback longer than face)
    let e = edge_between(
        &body,
        corner(&body, 5.0, 5.0, -5.0),
        corner(&body, 5.0, 5.0, 5.0),
    );
    let err = fillet_edges(&body, &[e], 15.0, Tolerance::default()).unwrap_err();
    assert!(matches!(err, KernelError::Unsupported { .. }), "{err}");
    assert!(err.to_string().contains("longer than the face"), "{err}");

    // 2. Curved-face chamfer refusal names Edge(id)
    let mut cyl = extrude(
        &Profile::circle(5.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("cyl");
    cyl.sweep = None;
    let seam = cyl
        .edges
        .iter()
        .find(|edge| matches!(cyl.curve(edge.curve), Some(CurveDef::Line { .. })))
        .expect("seam edge");
    let err2 = chamfer_edges(&cyl, &[seam.id], 1.0, Tolerance::default()).unwrap_err();
    assert!(matches!(err2, KernelError::Unsupported { .. }), "{err2}");
    assert!(
        err2.to_string()
            .contains(&format!("Edge({})", seam.id.value()))
            || err2.to_string().contains("same face"),
        "{err2}"
    );
}
