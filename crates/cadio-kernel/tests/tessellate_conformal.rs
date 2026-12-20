//! Conformal edge-first tessellation tests: watertightness, triangle budgets,
//! exact boundary sharing, and fast multi-hole planar triangulation.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::f64::consts::{PI, TAU};
use std::time::Instant;

use cadio_kernel::blend::fillet_edges;
use cadio_kernel::capability::Limit;
use cadio_kernel::{extrude, is_closed, mass, mesh_volume, revolve, tessellate};
use cadio_model::{
    Axis, Body, BodyKind, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop, Plane,
    Point2, Point3, Profile, Segment, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Turn,
    Vector3, Vertex,
};

fn circle_hole_cw(centre: Point2, radius: f64) -> Vec<Segment> {
    let p0 = Point2::new(centre.x + radius, centre.y);
    let p1 = Point2::new(centre.x - radius, centre.y);
    vec![
        Segment::Arc {
            centre,
            radius,
            from: p0,
            to: p1,
            turn: Turn::Cw,
        },
        Segment::Arc {
            centre,
            radius,
            from: p1,
            to: p0,
            turn: Turn::Cw,
        },
    ]
}

fn rim_removed(rim_radius: f64, r: f64) -> f64 {
    let area = r * r * (1.0 - PI * 0.25);
    let centroid_from_rim = r * (1.0 - 1.0 / (3.0 * (1.0 - PI * 0.25)));
    let _ = centroid_from_rim;
    // Pappus: corner square minus quarter circle, rotated about z-axis.
    // Square [R-r, R] x [0, r] has area r^2, centroid at R - r/2 -> V_sq = 2*PI*(R - r/2)*r^2.
    // Quarter circle of radius r centred at (R-r, 0) has centroid at (R-r) + 4r/(3*PI).
    let v_sq = TAU * (rim_radius - 0.5 * r) * r * r;
    let v_qcirc = TAU * (rim_radius - r + (4.0 * r) / (3.0 * PI)) * (0.25 * PI * r * r);
    let _ = area;
    v_sq - v_qcirc
}

#[test]
fn fillet_cylinder_rim_r2_is_watertight_under_budget_and_accurate() {
    let body = extrude(
        &Profile::circle(5.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("cylinder");
    let top_rim = body
        .edges
        .iter()
        .find(|edge| {
            matches!(
                body.curve(edge.curve),
                Some(CurveDef::Circle { centre, .. }) if (centre.z - 5.0).abs() < 1e-5
            )
        })
        .expect("top rim")
        .id;

    let blended = fillet_edges(&body, &[top_rim], 2.0, Tolerance::default()).expect("fillet r2");
    let mesh = tessellate(&blended.body, Tolerance::default()).expect("tessellate fillet r2");

    assert!(
        is_closed(&mesh),
        "fillet-cylinder-rim-r2 mesh must be watertight"
    );
    assert!(
        mesh.len() < 8_000,
        "fillet-cylinder-rim-r2 triangle count {} exceeds 8,000 budget",
        mesh.len()
    );

    let exact = PI * 25.0 * 10.0 - rim_removed(5.0, 2.0);
    let meshed = mesh_volume(&mesh);
    let rel_err = (meshed - exact).abs() / exact;
    assert!(
        rel_err < 2.5e-4,
        "fillet-cylinder-rim-r2 mesh volume {meshed} vs exact {exact} (rel_err={rel_err:.3e})"
    );
}

#[test]
fn eight_hole_plate_meshes_fast_and_watertight() {
    let mut holes = Vec::new();
    for row in [-4.0_f64, 4.0] {
        for col in [-12.0_f64, -4.0, 4.0, 12.0] {
            holes.push(circle_hole_cw(Point2::new(col, row), 1.5));
        }
    }
    let profile = Profile::rectangle(36.0, 16.0).with_holes(holes);
    let body = extrude(
        &profile,
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("8-hole plate");

    let start = Instant::now();
    let mesh = tessellate(&body, Tolerance::default()).expect("8-hole plate mesh");
    let elapsed = start.elapsed();

    assert!(
        elapsed.as_secs_f64() < 1.0,
        "8-hole plate tessellation took {:?} (expected < 1s)",
        elapsed
    );
    assert!(is_closed(&mesh), "8-hole plate mesh must be watertight");

    let exact = mass::volume(&body);
    let meshed = mesh_volume(&mesh);
    let rel_err = (meshed - exact).abs() / exact;
    assert!(
        rel_err < 1e-3,
        "8-hole plate mesh volume {meshed} vs exact {exact} (rel_err={rel_err:.3e})"
    );
}

#[test]
fn whole_torus_without_loops_wraps_seamlessly() {
    let major = 8.0;
    let minor = 2.0;
    let surface = SurfaceDef::torus(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        major,
        minor,
    );
    let body = Body {
        id: EntityId::new(1),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(2),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: Vec::new(),
                domain: Some(Domain::new(0.0, TAU, 0.0, TAU)),
                tolerance: Tolerance::default(),
            }],
        }],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![surface],
        curves: Vec::new(),
        tolerance: Tolerance::default(),
    };

    let mesh = tessellate(&body, Tolerance::default()).expect("whole torus");
    assert!(is_closed(&mesh), "whole torus must wrap seamlessly");
    let exact = 2.0 * PI * PI * major * minor * minor;
    let meshed = mesh_volume(&mesh);
    let rel_err = (meshed - exact).abs() / exact;
    assert!(
        rel_err < 5e-3,
        "whole torus mesh volume {meshed} vs exact {exact} (rel_err={rel_err:.3e})"
    );
}

#[test]
fn curved_two_loop_revolution_solid_meshes_closed_with_accurate_volume() {
    let z_axis = Vector3::new(0.0, 0.0, 1.0);
    // Generator: convex circular arc in the x-z plane from (3, 0, 0) to (2, 0, 4)
    // bulging outward around (4, 0, 2).
    let p_bot = Point3::new(3.0, 0.0, 0.0);
    let p_top = Point3::new(2.0, 0.0, 4.0);
    let arc_centre = Point3::new(0.5, 0.0, 1.5);
    let arc_normal = Vector3::new(0.0, -1.0, 0.0);
    let arc_r = arc_centre.distance(p_bot);
    let a0 = CurveDef::angle_of(arc_centre, arc_normal, p_bot);
    let a1 = CurveDef::angle_of(arc_centre, arc_normal, p_top);
    let mut span = a1 - a0;
    if span < 0.0 {
        span += TAU;
    }
    let gen_curve = CurveDef::Circle {
        centre: arc_centre,
        normal: arc_normal,
        radius: arc_r,
        start: a0,
        span,
    };

    let v_bot = Vertex {
        id: EntityId::new(1),
        point: p_bot,
        tolerance: Tolerance::default(),
    };
    let v_top = Vertex {
        id: EntityId::new(2),
        point: p_top,
        tolerance: Tolerance::default(),
    };
    let c_bot = CurveDef::circle(Point3::new(0.0, 0.0, 0.0), z_axis, 3.0);
    let c_top = CurveDef::circle(Point3::new(0.0, 0.0, 4.0), z_axis, 2.0);
    let e_bot = Edge {
        id: EntityId::new(10),
        curve: CurveRef(0),
        vertices: [v_bot.id, v_bot.id],
        tolerance: Tolerance::default(),
    };
    let e_top = Edge {
        id: EntityId::new(11),
        curve: CurveRef(1),
        vertices: [v_top.id, v_top.id],
        tolerance: Tolerance::default(),
    };
    let rev_surf = SurfaceDef::Revolution {
        axis_origin: Point3::new(0.0, 0.0, 0.0),
        axis_dir: z_axis,
        generator: Box::new(gen_curve),
    };
    let p_bot_surf = SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, 0.0),
        normal: Vector3::new(0.0, 0.0, -1.0),
    };
    let p_top_surf = SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, 4.0),
        normal: Vector3::new(0.0, 0.0, 1.0),
    };
    let loop_of = |eid: EntityId, sense: Sense| Loop {
        internal: false,
        split: None,
        coedges: vec![Coedge {
            edge: eid,
            sense,
            pcurve: None,
        }],
    };
    let body = Body {
        id: EntityId::new(100),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    id: EntityId::new(20),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![loop_of(e_bot.id, Sense::Reversed)],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: EntityId::new(21),
                    surface: SurfaceRef(1),
                    sense: Sense::Forward,
                    loops: vec![loop_of(e_top.id, Sense::Forward)],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: EntityId::new(22),
                    surface: SurfaceRef(2),
                    sense: Sense::Forward,
                    loops: vec![
                        loop_of(e_bot.id, Sense::Forward),
                        loop_of(e_top.id, Sense::Reversed),
                    ],
                    domain: Some(Domain::new(0.0, TAU, 0.0, 1.0)),
                    tolerance: Tolerance::default(),
                },
            ],
        }],
        edges: vec![e_bot, e_top],
        vertices: vec![v_bot, v_top],
        surfaces: vec![p_bot_surf, p_top_surf, rev_surf],
        curves: vec![c_bot, c_top],
        tolerance: Tolerance::default(),
    };

    let mesh = tessellate(&body, Tolerance::default()).expect("curved 2-loop revolution");
    assert!(
        is_closed(&mesh),
        "curved 2-loop revolution must be watertight"
    );
    let exact = mass::volume(&body);
    let meshed = mesh_volume(&mesh);
    let rel_err = (meshed - exact).abs() / exact;
    assert!(
        rel_err < 2e-3,
        "curved 2-loop revolution volume {meshed} vs exact {exact} (rel_err={rel_err:.3e})"
    );
}

#[test]
fn cone_frustum_and_sphere_bore_solid_mesh_closed_with_accurate_volume() {
    let plane = Plane::new(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, -1.0, 0.0),
        Vector3::new(1.0, 0.0, 0.0),
    );
    let cone_profile = Profile::from_segments(vec![
        Segment::Line {
            from: Point2::new(1.0, 0.0),
            to: Point2::new(4.0, 0.0),
        },
        Segment::Line {
            from: Point2::new(4.0, 0.0),
            to: Point2::new(2.0, 5.0),
        },
        Segment::Line {
            from: Point2::new(2.0, 5.0),
            to: Point2::new(1.0, 5.0),
        },
        Segment::Line {
            from: Point2::new(1.0, 5.0),
            to: Point2::new(1.0, 0.0),
        },
    ]);
    let cone_body = revolve(&cone_profile, plane, Axis::Z, Tolerance::default()).expect("cone");
    let cone_mesh = tessellate(&cone_body, Tolerance::default()).expect("cone mesh");
    assert!(is_closed(&cone_mesh), "cone frustum must be watertight");
    let cone_exact = mass::volume(&cone_body);
    let cone_meshed = mesh_volume(&cone_mesh);
    assert!(
        (cone_meshed - cone_exact).abs() / cone_exact < 1e-3,
        "cone volume {cone_meshed} vs {cone_exact}"
    );

    // Hemisphere solid: exercises SurfaceDef::Sphere cap conformal boundary with Plane cap.
    let z_axis = Vector3::new(0.0, 0.0, 1.0);
    let v_eq = Vertex {
        id: EntityId::new(1),
        point: Point3::new(5.0, 0.0, 0.0),
        tolerance: Tolerance::default(),
    };
    let eq_edge = Edge {
        id: EntityId::new(2),
        curve: CurveRef(0),
        vertices: [v_eq.id, v_eq.id],
        tolerance: Tolerance::default(),
    };
    let hemi = Body {
        id: EntityId::new(3),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    id: EntityId::new(10),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            edge: eq_edge.id,
                            sense: Sense::Forward,
                            pcurve: None,
                        }],
                    }],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: EntityId::new(11),
                    surface: SurfaceRef(1),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            edge: eq_edge.id,
                            sense: Sense::Reversed,
                            pcurve: None,
                        }],
                    }],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
            ],
        }],
        edges: vec![eq_edge],
        vertices: vec![v_eq],
        surfaces: vec![
            SurfaceDef::Sphere {
                centre: Point3::new(0.0, 0.0, 0.0),
                radius: 5.0,
            },
            SurfaceDef::Plane {
                origin: Point3::new(0.0, 0.0, 0.0),
                normal: Vector3::new(0.0, 0.0, -1.0),
            },
        ],
        curves: vec![CurveDef::circle(Point3::new(0.0, 0.0, 0.0), z_axis, 5.0)],
        tolerance: Tolerance::default(),
    };
    let hemi_mesh = tessellate(&hemi, Tolerance::default()).expect("hemisphere mesh");
    assert!(is_closed(&hemi_mesh), "hemisphere must be watertight");
    let hemi_exact = (2.0 / 3.0) * PI * 125.0;
    let hemi_meshed = mesh_volume(&hemi_mesh);
    assert!(
        (hemi_meshed - hemi_exact).abs() / hemi_exact < 5e-3,
        "hemisphere volume {hemi_meshed} vs {hemi_exact}"
    );
}

#[test]
fn multi_hole_plate_with_horizontal_rectangular_and_l_holes_exact_volume() {
    let rect_cw = |x0: f64, y0: f64, x1: f64, y1: f64| -> Vec<Segment> {
        let pts = [(x0, y0), (x0, y1), (x1, y1), (x1, y0)];
        (0..4)
            .map(|i| Segment::Line {
                from: Point2::new(pts[i].0, pts[i].1),
                to: Point2::new(pts[(i + 1) % 4].0, pts[(i + 1) % 4].1),
            })
            .collect()
    };
    let l_hole_cw = |x0: f64, y0: f64| -> Vec<Segment> {
        let pts = [
            (x0, y0),
            (x0, y0 + 4.0),
            (x0 + 4.0, y0 + 4.0),
            (x0 + 4.0, y0 + 2.0),
            (x0 + 2.0, y0 + 2.0),
            (x0 + 2.0, y0),
        ];
        (0..pts.len())
            .map(|i| Segment::Line {
                from: Point2::new(pts[i].0, pts[i].1),
                to: Point2::new(pts[(i + 1) % pts.len()].0, pts[(i + 1) % pts.len()].1),
            })
            .collect()
    };
    let holes = vec![
        rect_cw(-12.0, 2.0, -7.0, 6.0),
        rect_cw(-4.0, 2.0, 1.0, 6.0),
        l_hole_cw(4.0, 2.0),
        rect_cw(-12.0, -6.0, -7.0, -2.0),
        l_hole_cw(-4.0, -6.0),
        rect_cw(4.0, -6.0, 9.0, -2.0),
    ];
    let profile = Profile::rectangle(30.0, 20.0).with_holes(holes);
    let body = extrude(
        &profile,
        Limit::offset(2.0),
        Limit::offset(2.0),
        Tolerance::default(),
    )
    .expect("multi-hole rectangular/L plate");
    let mesh = tessellate(&body, Tolerance::default()).expect("mesh");
    assert!(
        is_closed(&mesh),
        "plate with horizontal rectangular/L holes must be watertight"
    );
    let exact = mass::volume(&body);
    let meshed = mesh_volume(&mesh);
    assert!(
        (meshed - exact).abs() < 1e-9,
        "exact volume mismatch: {meshed} vs {exact}"
    );
}

#[test]
fn unequal_ring_spherical_belt_meshes_watertight_and_accurate() {
    // Sphere of radius 10.0 centred at origin, sliced at z = 0.0 (r = 10.0) and z = 8.0 (r = 6.0).
    // The two rims have different radii (10 vs 6) and the top rim is split into 3 arcs,
    // guaranteeing unequal sample counts between the two belt rings.
    let r = 10.0;
    let z0 = 0.0;
    let r0 = 10.0;
    let z1 = 8.0;
    let r1 = 6.0;
    let z_axis = Vector3::new(0.0, 0.0, 1.0);

    let v_bot = Vertex {
        id: EntityId::new(1),
        point: Point3::new(r0, 0.0, z0),
        tolerance: Tolerance::default(),
    };
    let mut top_verts = Vec::new();
    for k in 0..3 {
        let a = (k as f64) * TAU / 3.0;
        top_verts.push(Vertex {
            id: EntityId::new(2 + k as u64),
            point: Point3::new(r1 * a.cos(), r1 * a.sin(), z1),
            tolerance: Tolerance::default(),
        });
    }

    let c_bot = CurveDef::circle(Point3::new(0.0, 0.0, z0), z_axis, r0);
    let mut curves = vec![c_bot];
    let mut top_edges = Vec::new();
    for k in 0..3 {
        let a0 = (k as f64) * TAU / 3.0;
        curves.push(CurveDef::Circle {
            centre: Point3::new(0.0, 0.0, z1),
            normal: z_axis,
            radius: r1,
            start: a0,
            span: TAU / 3.0,
        });
        top_edges.push(Edge {
            id: EntityId::new(11 + k as u64),
            curve: CurveRef(1 + k),
            vertices: [top_verts[k].id, top_verts[(k + 1) % 3].id],
            tolerance: Tolerance::default(),
        });
    }
    let e_bot = Edge {
        id: EntityId::new(10),
        curve: CurveRef(0),
        vertices: [v_bot.id, v_bot.id],
        tolerance: Tolerance::default(),
    };

    let sphere_surf = SurfaceDef::Sphere {
        centre: Point3::new(0.0, 0.0, 0.0),
        radius: r,
    };
    let bot_plane = SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, z0),
        normal: Vector3::new(0.0, 0.0, -1.0),
    };
    let top_plane = SurfaceDef::Plane {
        origin: Point3::new(0.0, 0.0, z1),
        normal: Vector3::new(0.0, 0.0, 1.0),
    };

    let bot_loop = Loop {
        internal: false,
        split: None,
        coedges: vec![Coedge {
            edge: e_bot.id,
            sense: Sense::Forward,
            pcurve: None,
        }],
    };
    let top_loop = Loop {
        internal: false,
        split: None,
        coedges: top_edges
            .iter()
            .map(|e| Coedge {
                edge: e.id,
                sense: Sense::Forward,
                pcurve: None,
            })
            .collect(),
    };
    let top_loop_rev = Loop {
        internal: false,
        split: None,
        coedges: top_edges
            .iter()
            .rev()
            .map(|e| Coedge {
                edge: e.id,
                sense: Sense::Reversed,
                pcurve: None,
            })
            .collect(),
    };

    let mut vertices = vec![v_bot];
    vertices.extend(top_verts);
    let mut edges = vec![e_bot];
    edges.extend(top_edges);

    let body = Body {
        id: EntityId::new(100),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    id: EntityId::new(20),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![bot_loop.clone(), top_loop_rev],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: EntityId::new(21),
                    surface: SurfaceRef(1),
                    sense: Sense::Forward,
                    loops: vec![bot_loop],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: EntityId::new(22),
                    surface: SurfaceRef(2),
                    sense: Sense::Forward,
                    loops: vec![top_loop],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
            ],
        }],
        edges,
        vertices,
        surfaces: vec![sphere_surf, bot_plane, top_plane],
        curves,
        tolerance: Tolerance::default(),
    };

    let mesh = tessellate(&body, Tolerance::default()).expect("unequal-ring spherical belt");
    assert!(
        is_closed(&mesh),
        "unequal-ring spherical belt solid must be watertight"
    );
    // Exact volume of spherical zone between z=0 and z=8 on sphere of radius 10:
    // V = pi * h / 6 * (3*r0^2 + 3*r1^2 + h^2) = pi * 8 / 6 * (300 + 108 + 64) = pi * 472 * 8 / 6
    let h = z1 - z0;
    let exact = PI * h / 6.0 * (3.0 * r0 * r0 + 3.0 * r1 * r1 + h * h);
    let meshed = mesh_volume(&mesh);
    let rel_err = (meshed - exact).abs() / exact;
    assert!(
        rel_err < 5e-3,
        "spherical belt volume {meshed} vs exact {exact} (rel_err={rel_err:.3e})"
    );
}

#[test]
fn multi_loop_holed_sphere_meshes_without_refusal() {
    // Upper hemisphere cap (z = 0, r = 10) with a circular hole around the north pole (z = 8, r = 6)
    // plus an off-axis small hole on the hemisphere, giving 3 loops on one Sphere face.
    let r = 10.0;
    let z_axis = Vector3::new(0.0, 0.0, 1.0);
    let v0 = Vertex {
        id: EntityId::new(1),
        point: Point3::new(10.0, 0.0, 0.0),
        tolerance: Tolerance::default(),
    };
    let v1 = Vertex {
        id: EntityId::new(2),
        point: Point3::new(6.0, 0.0, 8.0),
        tolerance: Tolerance::default(),
    };
    // Small hole at (0, 6, 8)?? No, on sphere r=10: let's place a small circle at z=6 (r_ring=8)
    // Actually 2 loops on a sphere cap (outer at z=0, inner hole at x=6, r_hole=2 projected):
    // Let's use a 3-loop spherical face: outer at z=0, inner pole-hole at z=8, and a 2nd inner hole
    // on the side (centre along +y at y=6, z=6? Better: exact circle on sphere = plane intersection).
    // A plane at distance d=9.5 from origin along (0, 1, 1)/sqrt(2) cuts a circle of radius sqrt(100 - 90.25) = sqrt(9.75).
    let n_hole = Vector3::new(0.0, 1.0, 1.0).normalized().unwrap();
    let d_hole: f64 = 9.5;
    let r_hole = (r * r - d_hole * d_hole).sqrt();
    let c_hole_centre = Point3::new(0.0, n_hole.y * d_hole, n_hole.z * d_hole);
    let hole_start = cadio_model::CurveDef::basis(n_hole).0;
    let v2 = Vertex {
        id: EntityId::new(3),
        point: c_hole_centre + hole_start * r_hole,
        tolerance: Tolerance::default(),
    };

    let c0 = CurveDef::circle(Point3::new(0.0, 0.0, 0.0), z_axis, 10.0);
    let c1 = CurveDef::circle(Point3::new(0.0, 0.0, 8.0), z_axis, 6.0);
    let c2 = CurveDef::circle(c_hole_centre, n_hole, r_hole);
    let e0 = Edge {
        id: EntityId::new(10),
        curve: CurveRef(0),
        vertices: [v0.id, v0.id],
        tolerance: Tolerance::default(),
    };
    let e1 = Edge {
        id: EntityId::new(11),
        curve: CurveRef(1),
        vertices: [v1.id, v1.id],
        tolerance: Tolerance::default(),
    };
    let e2 = Edge {
        id: EntityId::new(12),
        curve: CurveRef(2),
        vertices: [v2.id, v2.id],
        tolerance: Tolerance::default(),
    };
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
                loops: vec![
                    Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            edge: e0.id,
                            sense: Sense::Forward,
                            pcurve: None,
                        }],
                    },
                    Loop {
                        internal: true,
                        split: None,
                        coedges: vec![Coedge {
                            edge: e1.id,
                            sense: Sense::Reversed,
                            pcurve: None,
                        }],
                    },
                    Loop {
                        internal: true,
                        split: None,
                        coedges: vec![Coedge {
                            edge: e2.id,
                            sense: Sense::Reversed,
                            pcurve: None,
                        }],
                    },
                ],
                domain: None,
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![e0, e1, e2],
        vertices: vec![v0, v1, v2],
        surfaces: vec![SurfaceDef::Sphere {
            centre: Point3::new(0.0, 0.0, 0.0),
            radius: r,
        }],
        curves: vec![c0, c1, c2],
        tolerance: Tolerance::default(),
    };

    let mesh = tessellate(&body, Tolerance::default()).expect("multi-loop holed sphere");
    assert!(
        !mesh.is_empty(),
        "multi-loop holed sphere must produce non-empty triangles"
    );
}

#[test]
fn folded_control_net_trimmed_nurbs_meshes_without_refusal() {
    use cadio_model::NurbsSurface;
    // Construct a rational B-spline surface whose control net folds back on itself
    // (negative dot product between consecutive control columns -> `nurbs::folds == true`).
    let surface = NurbsSurface::new(
        2,
        1,
        vec![
            vec![Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 4.0, 0.0)],
            vec![Point3::new(3.0, 0.0, 0.0), Point3::new(3.0, 4.0, 0.0)],
            vec![Point3::new(1.0, 0.0, 0.0), Point3::new(1.0, 4.0, 0.0)],
        ],
        vec![vec![1.0, 1.0], vec![1.0, 1.0], vec![1.0, 1.0]],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        vec![0.0, 0.0, 1.0, 1.0],
    )
    .expect("valid nurbs");
    assert!(
        cadio_kernel::nurbs::folds(&surface),
        "test surface must trigger nurbs::folds"
    );
    // Trim the folded NURBS surface with a boundary loop over its [0, 0.4] x [0, 1] active
    // region (before the fold), matching a tight rational fillet/blend.
    let p00 = cadio_kernel::nurbs::evaluate(&surface, 0.0, 0.0).0;
    let p10 = cadio_kernel::nurbs::evaluate(&surface, 0.4, 0.0).0;
    let p11 = cadio_kernel::nurbs::evaluate(&surface, 0.4, 1.0).0;
    let p01 = cadio_kernel::nurbs::evaluate(&surface, 0.0, 1.0).0;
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
    let seg = |a: Point3, b: Point3| CurveDef::Line {
        origin: a,
        direction: (Vector3::from(b) - Vector3::from(a)).normalized().unwrap(),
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
    let body = Body {
        id: EntityId::new(102),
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
        curves: vec![seg(p00, p10), seg(p10, p11), seg(p11, p01), seg(p01, p00)],
        tolerance: Tolerance::default(),
    };

    let mesh = tessellate(&body, Tolerance::default()).expect("folded NURBS must not be refused");
    assert!(!mesh.is_empty(), "folded NURBS must produce triangles");
}

#[test]
fn large_radius_shallow_arc_torus_stays_under_budget_and_watertight() {
    let major = 100.0;
    let minor = 5.0;
    let surface = SurfaceDef::torus(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        major,
        minor,
    );
    let body = Body {
        id: EntityId::new(103),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(20),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: Vec::new(),
                domain: Some(Domain::new(0.0, TAU, 0.0, TAU)),
                tolerance: Tolerance::default(),
            }],
        }],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![surface],
        curves: Vec::new(),
        tolerance: Tolerance::default(),
    };

    let mesh = tessellate(&body, Tolerance::default()).expect("large-radius torus");
    assert!(is_closed(&mesh), "large-radius torus must be watertight");
    assert!(
        mesh.len() < 15_000,
        "large-radius torus triangle count {} exceeds 15,000 budget",
        mesh.len()
    );
}

#[test]
fn major_spherical_cap_over_90_deg_with_hole_meshes_without_refusal() {
    // Sphere of radius 10.0, major cap (> 90 deg) bounded by z = -5.0 (r = sqrt(75)) covering
    // the north pole (+Z), with a circular hole at z = 8.0 (r = 6.0).
    let r: f64 = 10.0;
    let z_outer: f64 = -5.0;
    let r_outer = (r * r - z_outer * z_outer).sqrt();
    let z_hole = 8.0;
    let r_hole = 6.0;
    let z_axis = Vector3::new(0.0, 0.0, 1.0);

    let v0 = Vertex {
        id: EntityId::new(1),
        point: Point3::new(r_outer, 0.0, z_outer),
        tolerance: Tolerance::default(),
    };
    let v1 = Vertex {
        id: EntityId::new(2),
        point: Point3::new(r_hole, 0.0, z_hole),
        tolerance: Tolerance::default(),
    };
    let e0 = Edge {
        id: EntityId::new(10),
        curve: CurveRef(0),
        vertices: [v0.id, v0.id],
        tolerance: Tolerance::default(),
    };
    let e1 = Edge {
        id: EntityId::new(11),
        curve: CurveRef(1),
        vertices: [v1.id, v1.id],
        tolerance: Tolerance::default(),
    };
    let body = Body {
        id: EntityId::new(104),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(20),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![
                    Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            edge: e0.id,
                            sense: Sense::Forward,
                            pcurve: None,
                        }],
                    },
                    Loop {
                        internal: true,
                        split: None,
                        coedges: vec![Coedge {
                            edge: e1.id,
                            sense: Sense::Reversed,
                            pcurve: None,
                        }],
                    },
                ],
                domain: None,
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![e0, e1],
        vertices: vec![v0, v1],
        surfaces: vec![SurfaceDef::Sphere {
            centre: Point3::new(0.0, 0.0, 0.0),
            radius: r,
        }],
        curves: vec![
            CurveDef::circle(Point3::new(0.0, 0.0, z_outer), z_axis, r_outer),
            CurveDef::circle(Point3::new(0.0, 0.0, z_hole), z_axis, r_hole),
        ],
        tolerance: Tolerance::default(),
    };

    let mesh = tessellate(&body, Tolerance::default()).expect("major holed spherical cap");
    assert!(
        !mesh.is_empty(),
        "major (>90 deg) holed spherical cap must produce triangles"
    );
    // Verify the mesh actually covers the upper hemisphere (z > 0) rather than the missing bottom cap.
    assert!(
        mesh.iter()
            .any(|t| t.a.z > 5.0 || t.b.z > 5.0 || t.c.z > 5.0),
        "major holed spherical cap must cover the active upper hemisphere (z > 5.0)"
    );
}

#[test]
fn cylinder_with_nurbs_side_hole_loop_marked_non_internal_meshes_hole_conformally() {
    use cadio_model::NurbsCurve;
    // Cylinder of radius 5 along +Z from z = 0 to z = 10, with an outer loop at z = 0..10
    // (Circle + seam + Circle + seam) and a 2nd loop (`internal: false` as STEP exports)
    // representing a NURBS side-bore hole on the +X wall around (5, 0, 5).
    let r: f64 = 5.0;
    let z_axis = Vector3::new(0.0, 0.0, 1.0);
    let v_bot = Vertex {
        id: EntityId::new(1),
        point: Point3::new(-r, 0.0, 0.0),
        tolerance: Tolerance::default(),
    };
    let v_top = Vertex {
        id: EntityId::new(2),
        point: Point3::new(-r, 0.0, 10.0),
        tolerance: Tolerance::default(),
    };
    let pt_on_cyl = |u: f64, z: f64| Point3::new(r * u.cos(), r * u.sin(), z);
    let p0 = pt_on_cyl(-0.15, 4.0);
    let p1 = pt_on_cyl(0.15, 4.0);
    let p2 = pt_on_cyl(0.15, 6.0);
    let p3 = pt_on_cyl(-0.15, 6.0);
    let v_h = Vertex {
        id: EntityId::new(3),
        point: p0,
        tolerance: Tolerance::default(),
    };
    let hole_nurbs = NurbsCurve::new(
        1,
        vec![p0, p3, p2, p1, p0],
        vec![1.0; 5],
        vec![0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0],
    )
    .expect("valid nurbs");

    let c_bot = CurveDef::Circle {
        centre: Point3::new(0.0, 0.0, 0.0),
        normal: z_axis,
        radius: r,
        start: PI,
        span: TAU,
    };
    let c_top = CurveDef::Circle {
        centre: Point3::new(0.0, 0.0, 10.0),
        normal: z_axis,
        radius: r,
        start: PI,
        span: TAU,
    };
    let c_seam = CurveDef::Line {
        origin: Point3::new(-r, 0.0, 0.0),
        direction: z_axis,
        length: 10.0,
    };
    let c_hole = CurveDef::Nurbs(hole_nurbs);

    let e_bot = Edge {
        id: EntityId::new(10),
        curve: CurveRef(0),
        vertices: [v_bot.id, v_bot.id],
        tolerance: Tolerance::default(),
    };
    let e_top = Edge {
        id: EntityId::new(11),
        curve: CurveRef(1),
        vertices: [v_top.id, v_top.id],
        tolerance: Tolerance::default(),
    };
    let e_seam = Edge {
        id: EntityId::new(12),
        curve: CurveRef(2),
        vertices: [v_bot.id, v_top.id],
        tolerance: Tolerance::default(),
    };
    let e_hole = Edge {
        id: EntityId::new(13),
        curve: CurveRef(3),
        vertices: [v_h.id, v_h.id],
        tolerance: Tolerance::default(),
    };

    let cyl_surf = SurfaceDef::Cylinder {
        origin: Point3::new(0.0, 0.0, 0.0),
        axis: z_axis,
        radius: r,
    };

    let body = Body {
        id: EntityId::new(105),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: EntityId::new(20),
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![
                    Loop {
                        internal: false,
                        split: None,
                        coedges: vec![
                            Coedge {
                                edge: e_seam.id,
                                sense: Sense::Forward,
                                pcurve: None,
                            },
                            Coedge {
                                edge: e_top.id,
                                sense: Sense::Forward,
                                pcurve: None,
                            },
                            Coedge {
                                edge: e_seam.id,
                                sense: Sense::Reversed,
                                pcurve: None,
                            },
                            Coedge {
                                edge: e_bot.id,
                                sense: Sense::Reversed,
                                pcurve: None,
                            },
                        ],
                    },
                    Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            edge: e_hole.id,
                            sense: Sense::Forward,
                            pcurve: None,
                        }],
                    },
                ],
                domain: None,
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![e_bot, e_top, e_seam, e_hole],
        vertices: vec![v_bot, v_top, v_h],
        surfaces: vec![cyl_surf],
        curves: vec![c_bot, c_top, c_seam, c_hole],
        tolerance: Tolerance::default(),
    };

    let mesh = tessellate(&body, Tolerance::default()).expect("holed cylinder wall");
    assert!(
        !mesh.is_empty(),
        "holed cylinder wall must produce triangles"
    );
    let hits_hole_center = mesh.iter().any(|t| {
        let cx = (t.a.x + t.b.x + t.c.x) / 3.0;
        let cy = (t.a.y + t.b.y + t.c.y) / 3.0;
        let cz = (t.a.z + t.b.z + t.c.z) / 3.0;
        (cx - r).abs() < 0.05 && cy.abs() < 0.05 && (cz - 5.0).abs() < 0.1
    });
    assert!(
        !hits_hole_center,
        "cylinder wall must cut out the internal=false NURBS side-bore hole"
    );
}

#[test]
fn a_regular_patch_meets_an_edge_sampled_neighbour_without_a_t_junction() {
    use cadio_model::{NurbsSurface, PCurve};
    let tol = Tolerance::default();
    let mut body = extrude(
        &Profile::rectangle(8., 4.),
        Limit::offset(1.),
        Limit::offset(1.),
        tol,
    )
    .expect("valid box geometry");
    // Leave one planar face. Its neighbours use edge samples, while the
    // opposite face uses a regular grid with a midpoint on each side.
    for i in 1..body.shells[0].faces.len() {
        let mut face = body.shells[0].faces[i].clone();
        let corners = [
            Point2::new(0., 0.),
            Point2::new(1., 0.),
            Point2::new(1., 1.),
            Point2::new(0., 1.),
        ];
        let mut points = Vec::new();
        for (j, c) in face.loops[0].coedges.iter_mut().enumerate() {
            let e = body.edge(c.edge).expect("valid box geometry");
            let backwards = c.sense == Sense::Reversed;
            points.push(
                body.vertex(e.vertices[usize::from(backwards)])
                    .unwrap()
                    .point,
            );
            let (mut from, mut to) = (corners[j], corners[(j + 1) % 4]);
            if c.sense != body.edge_curve_sense(e) {
                std::mem::swap(&mut from, &mut to);
            }
            c.pcurve = Some(PCurve::Line2 { from, to });
        }
        // The extrusion's wires run clockwise from outside the material.
        face.sense = Sense::Reversed;
        face.domain = Some(Domain::new(0., 1., 0., 1.));
        body.surfaces[face.surface.0] = SurfaceDef::nurbs(NurbsSurface {
            degree_u: 1,
            degree_v: 1,
            knots_u: vec![0., 0., 1., 1.],
            knots_v: vec![0., 0., 1., 1.],
            control: vec![vec![points[0], points[3]], vec![points[1], points[2]]],
            weights: vec![vec![1.; 2]; 2],
        });
        body.shells[0].faces[i] = face;
    }
    let check = |body: &cadio_model::Body| {
        cadio_kernel::validate::validate(body).expect("valid box geometry");
        for linear in [tol.linear() * 0.01, tol.linear(), 0.01] {
            let mesh = tessellate(body, tol.with_linear(linear).expect("valid linear tol"))
                .expect("valid box geometry");
            assert!(is_closed(&mesh));
            assert!((mesh_volume(&mesh) - 64.).abs() < 1e-9);
        }
    };
    check(&body);
    // A shared vertex may lie just inside one side of a support. Both
    // strips still need the exact cached corner, including at a T-junction.
    for face in &body.shells[0].faces[1..] {
        let mut shifted = body.clone();
        let SurfaceDef::Nurbs(patch) = &mut shifted.surfaces[face.surface.0] else {
            unreachable!()
        };
        let direction = (patch.control[0][0] - patch.control[1][0])
            .normalized()
            .unwrap();
        patch.control[0][0] = patch.control[0][0] + direction * (tol.linear() * 0.1);
        check(&shifted);
    }
}

fn bulging_block() -> Body {
    use cadio_model::{NurbsCurve, NurbsSurface};
    // A box 4 x 2 x 2 with the wall x(z) = 2 + 1.5 (1-z²).
    let tol = Tolerance::default();
    let mut body = extrude(
        &Profile::rectangle(4., 2.),
        Limit::offset(1.),
        Limit::offset(1.),
        tol,
    )
    .expect("box");
    let knots = vec![0., 0., 0., 1., 1., 1.];
    let side = |y: f64| {
        vec![
            Point3::new(2., y, -1.),
            Point3::new(5., y, 0.),
            Point3::new(2., y, 1.),
        ]
    };
    for c in &mut body.curves {
        let (a, b) = (c.point_at(0.), c.point_at(1.));
        if a.x == 2. && b.x == 2. && a.z != b.z {
            let mut control = side(a.y);
            if a.z > b.z {
                control.reverse();
            }
            *c = CurveDef::Nurbs(
                NurbsCurve::new(2, control, vec![1.; 3], knots.clone()).expect("curved edge"),
            );
        }
    }
    for face in &mut body.shells[0].faces {
        for c in &mut face.loops[0].coedges {
            c.pcurve = None;
        }
        if matches!(body.surfaces[face.surface.0],SurfaceDef::Plane{normal,origin} if origin.x==2. && normal.x.abs()==1.)
        {
            body.surfaces[face.surface.0] = SurfaceDef::nurbs(NurbsSurface {
                degree_u: 1,
                degree_v: 2,
                knots_u: vec![0., 0., 1., 1.],
                knots_v: knots.clone(),
                control: vec![side(-1.), side(1.)],
                weights: vec![vec![1.; 3]; 2],
            });
            face.sense = Sense::Forward;
            face.domain = Some(Domain::new(0., 1., 0., 1.));
        }
    }
    cadio_kernel::pcurve::fill_pcurves(&mut body);
    cadio_kernel::validate::validate(&body).expect("solid with a curved wall");
    body
}

#[test]
fn curved_sides_are_sampled_across_the_entire_boundary_strip() {
    let body = bulging_block();
    let tol = Tolerance::default();
    let mesh = tessellate(&body, tol).expect("conforming mesh");
    assert!(is_closed(&mesh));
    let volume = mesh_volume(&mesh);
    assert!((volume - 20.).abs() < 0.002, "mesh {volume}");
}

// Extend the support to z = ±2 while the coedges still bound z = ±1.
fn extended_panel() -> Body {
    let mut body = bulging_block();
    let face = body.shells[0]
        .faces
        .iter_mut()
        .find(|face| matches!(&body.surfaces[face.surface.0], SurfaceDef::Nurbs(_)))
        .expect("panel");
    let SurfaceDef::Nurbs(panel) = &mut body.surfaces[face.surface.0] else {
        unreachable!()
    };
    for row in &mut panel.control {
        let y = row[0].y;
        *row = vec![
            Point3::new(-2.5, y, -2.),
            Point3::new(9.5, y, 0.),
            Point3::new(-2.5, y, 2.),
        ];
    }
    for c in &mut face.loops[0].coedges {
        let e = body.edges.iter().find(|e| e.id == c.edge).expect("edge");
        let uv = |t| {
            let p = body.curves[e.curve.0].point_at(t);
            Point2::new((p.y + 1.) / 2., (p.z + 2.) / 4.)
        };
        c.pcurve = Some(cadio_model::PCurve::Line2 {
            from: uv(0.),
            to: uv(1.),
        });
    }
    cadio_kernel::validate::validate(&body).expect("bounded panel");
    body
}

#[test]
fn extending_a_panel_beyond_the_contact_rails_preserves_area_and_volume() {
    // Integrate 2*(4+1.5*(1-z²)) for volume and 2*sqrt(1+9z²) for the wall.
    let expected = 40. + 2. * (10_f64.sqrt() + 3_f64.asinh() / 3.);
    for body in [bulging_block(), extended_panel()] {
        let v = mass::try_volume(&body).expect("volume");
        let a = mass::try_area(&body).expect("area");
        assert!((v - 20.).abs() < 1e-8, "volume {v}");
        assert!((a - expected).abs() < 1e-7, "area {a}");
    }
}

#[test]
fn a_trim_separated_from_its_support_has_no_trustworthy_measure() {
    let mut body = extended_panel();
    for surface in &mut body.surfaces {
        if let SurfaceDef::Nurbs(panel) = surface {
            for row in &mut panel.control {
                row[1].x += 0.1;
            }
        }
    }
    assert!(cadio_kernel::validate::validate(&body).is_err());
    assert!(mass::try_volume(&body).is_err());
    assert!(mass::try_area(&body).is_err());
}

#[test]
fn reversing_edge_storage_keeps_the_same_trim_walk() {
    let mut body = extended_panel();
    let edge = body
        .edges
        .iter_mut()
        .find(|e| {
            matches!(body.curves[e.curve.0], CurveDef::Nurbs(_))
                && body.curves[e.curve.0].point_at(0.).y > 0.
        })
        .expect("outer rail");
    edge.vertices.reverse();
    for face in &mut body.shells[0].faces {
        for coedge in &mut face.loops[0].coedges {
            if coedge.edge == edge.id {
                coedge.sense = coedge.sense.flipped();
            }
        }
    }
    cadio_kernel::validate::validate(&body).expect("same boundary");
    let v = mass::try_volume(&body).expect("volume");
    assert!((v - 20.).abs() < 1e-8, "volume {v}");
}

#[test]
fn a_shared_corner_closes_analytic_trim_walks_on_a_wide_support() {
    use cadio_model::PCurve;
    let mut body = extended_panel();
    let face = body.shells[0]
        .faces
        .iter_mut()
        .find(|face| matches!(&body.surfaces[face.surface.0], SurfaceDef::Nurbs(_)))
        .unwrap();
    let SurfaceDef::Nurbs(panel) = &mut body.surfaces[face.surface.0] else {
        unreachable!()
    };
    // Extend the support along y, leaving the part between -1 and +1.
    for p in &mut panel.control[0] {
        p.y = -1023.;
    }
    for c in &mut face.loops[0].coedges {
        let Some(PCurve::Line2 { from, to }) = &mut c.pcurve else {
            unreachable!()
        };
        for p in [&mut *from, &mut *to] {
            p.x = 1. - (1. - p.x) / 512.;
        }
        if from.x == 1. && to.x == 1. {
            // Move one end within tolerance. Leaving this gap would
            // integrate a strip across the entire 1024 mm support.
            to.y += body.tolerance.linear() / 32.;
        }
    }
    cadio_kernel::validate::validate(&body).expect("admissible trim");
    let expected = 40. + 2. * (10_f64.sqrt() + 3_f64.asinh() / 3.);
    let a = mass::try_area(&body).expect("area");
    let v = mass::try_volume(&body).expect("volume");
    assert!((a - expected).abs() < 1e-7, "area {a}, volume {v}");
    assert!((v - 20.).abs() < 1e-8, "volume {v}");
}
