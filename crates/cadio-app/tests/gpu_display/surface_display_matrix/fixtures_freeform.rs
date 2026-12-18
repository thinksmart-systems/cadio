//! Freeform NURBS, extrusion, and revolution `SurfaceDef` fixture body constructors.

use std::f64::consts::{FRAC_PI_2, PI};

use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop,
    NurbsCurve, NurbsSurface, Point3, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3,
    Vertex,
};

pub(super) fn open_nurbs_extrusion_sheet() -> Body {
    let mut b = Builder::new();
    let gen_low = CurveDef::Nurbs(
        NurbsCurve::new(
            3,
            vec![
                Point3::new(-6.0, -2.0, 0.0),
                Point3::new(-2.0, 4.0, 0.0),
                Point3::new(2.0, -4.0, 0.0),
                Point3::new(6.0, 2.0, 0.0),
            ],
            vec![1.0; 4],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .expect("cubic spline"),
    );
    let gen_high = CurveDef::Nurbs(
        NurbsCurve::new(
            3,
            vec![
                Point3::new(-6.0, -2.0, 8.0),
                Point3::new(-2.0, 4.0, 8.0),
                Point3::new(2.0, -4.0, 8.0),
                Point3::new(6.0, 2.0, 8.0),
            ],
            vec![1.0; 4],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .expect("cubic spline"),
    );
    let p_l0 = gen_low.point_at(0.0);
    let p_l1 = gen_low.point_at(1.0);
    let p_h0 = gen_high.point_at(0.0);
    let p_h1 = gen_high.point_at(1.0);
    let v: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let e: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let f = b.id();
    Body {
        kind: BodyKind::Sheet,
        id: b.id(),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: f,
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![
                        Coedge {
                            edge: e[0],
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e[1],
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e[2],
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e[3],
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                }],
                domain: None,
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![
            Edge {
                id: e[0],
                curve: CurveRef(0),
                vertices: [v[0], v[1]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e[1],
                curve: CurveRef(1),
                vertices: [v[1], v[2]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e[2],
                curve: CurveRef(2),
                vertices: [v[3], v[2]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e[3],
                curve: CurveRef(3),
                vertices: [v[0], v[3]],
                tolerance: Tolerance::default(),
            },
        ],
        vertices: vec![
            Vertex {
                id: v[0],
                point: p_l0,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: v[1],
                point: p_l1,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: v[2],
                point: p_h1,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: v[3],
                point: p_h0,
                tolerance: Tolerance::default(),
            },
        ],
        surfaces: vec![SurfaceDef::Extrusion {
            generator: Box::new(gen_low.clone()),
            direction: Vector3::new(0.0, 0.0, 1.0),
        }],
        curves: vec![
            gen_low,
            CurveDef::line(p_l1, p_h1),
            gen_high,
            CurveDef::line(p_l0, p_h0),
        ],
        tolerance: Tolerance::default(),
    }
}

pub(super) fn closed_revolution_sector_solid() -> Body {
    let mut b = Builder::new();
    let (r_in, r_out, height) = (3.0, 6.0, 8.0);
    let z_axis = Vector3::new(0.0, 0.0, 1.0);
    let p = |r: f64, a: f64, z: f64| Point3::new(r * a.cos(), r * a.sin(), z);
    let pts = [
        p(r_in, 0.0, 0.0),
        p(r_out, 0.0, 0.0),
        p(r_out, 0.0, height),
        p(r_in, 0.0, height),
        p(r_in, FRAC_PI_2, 0.0),
        p(r_out, FRAC_PI_2, 0.0),
        p(r_out, FRAC_PI_2, height),
        p(r_in, FRAC_PI_2, height),
    ];
    let verts: Vec<EntityId> = (0..8).map(|_| b.id()).collect();
    let edgs: Vec<EntityId> = (0..12).map(|_| b.id()).collect();
    let arc_start = CurveDef::angle_of(
        Point3::new(0.0, 0.0, 0.0),
        z_axis,
        Point3::new(1.0, 0.0, 0.0),
    );
    let curves = vec![
        CurveDef::line(pts[0], pts[1]),
        CurveDef::line(pts[1], pts[2]),
        CurveDef::line(pts[2], pts[3]),
        CurveDef::line(pts[3], pts[0]),
        CurveDef::line(pts[4], pts[5]),
        CurveDef::line(pts[5], pts[6]),
        CurveDef::line(pts[6], pts[7]),
        CurveDef::line(pts[7], pts[4]),
        CurveDef::arc(
            Point3::new(0.0, 0.0, 0.0),
            z_axis,
            r_in,
            arc_start,
            FRAC_PI_2,
        ),
        CurveDef::arc(
            Point3::new(0.0, 0.0, 0.0),
            z_axis,
            r_out,
            arc_start,
            FRAC_PI_2,
        ),
        CurveDef::arc(
            Point3::new(0.0, 0.0, height),
            z_axis,
            r_out,
            arc_start,
            FRAC_PI_2,
        ),
        CurveDef::arc(
            Point3::new(0.0, 0.0, height),
            z_axis,
            r_in,
            arc_start,
            FRAC_PI_2,
        ),
    ];
    let edge_verts = [
        [0, 1],
        [1, 2],
        [2, 3],
        [3, 0],
        [4, 5],
        [5, 6],
        [6, 7],
        [7, 4],
        [0, 4],
        [1, 5],
        [2, 6],
        [3, 7],
    ];
    let edges: Vec<Edge> = edge_verts
        .iter()
        .enumerate()
        .map(|(i, [i0, i1])| Edge {
            id: edgs[i],
            curve: CurveRef(i),
            vertices: [verts[*i0], verts[*i1]],
            tolerance: Tolerance::default(),
        })
        .collect();
    let vertices: Vec<Vertex> = verts
        .iter()
        .zip(pts)
        .map(|(&id, point)| Vertex {
            id,
            point,
            tolerance: Tolerance::default(),
        })
        .collect();
    let surfaces = vec![
        SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, -1.0, 0.0)),
        SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(-1.0, 0.0, 0.0)),
        SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, -1.0)),
        SurfaceDef::plane(Point3::new(0.0, 0.0, height), Vector3::new(0.0, 0.0, 1.0)),
        SurfaceDef::revolution(
            Point3::new(0.0, 0.0, 0.0),
            z_axis,
            CurveDef::line(
                Point3::new(r_out, 0.0, 0.0),
                Point3::new(r_out, 0.0, height),
            ),
        ),
        SurfaceDef::revolution(
            Point3::new(0.0, 0.0, 0.0),
            z_axis,
            CurveDef::line(Point3::new(r_in, 0.0, 0.0), Point3::new(r_in, 0.0, height)),
        ),
    ];
    let mk_loop = |pairs: &[(usize, Sense)]| Loop {
        internal: false,
        split: None,
        coedges: pairs
            .iter()
            .map(|&(idx, sense)| Coedge {
                edge: edgs[idx],
                sense,
                pcurve: None,
            })
            .collect(),
    };
    let domain = Some(Domain::new(0.0, FRAC_PI_2, 0.0, 1.0));
    Body {
        kind: BodyKind::Solid,
        id: b.id(),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    id: b.id(),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![mk_loop(&[
                        (0, Sense::Forward),
                        (1, Sense::Forward),
                        (2, Sense::Forward),
                        (3, Sense::Forward),
                    ])],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: b.id(),
                    surface: SurfaceRef(1),
                    sense: Sense::Forward,
                    loops: vec![mk_loop(&[
                        (4, Sense::Reversed),
                        (7, Sense::Reversed),
                        (6, Sense::Reversed),
                        (5, Sense::Reversed),
                    ])],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: b.id(),
                    surface: SurfaceRef(2),
                    sense: Sense::Forward,
                    loops: vec![mk_loop(&[
                        (0, Sense::Reversed),
                        (8, Sense::Forward),
                        (4, Sense::Forward),
                        (9, Sense::Reversed),
                    ])],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: b.id(),
                    surface: SurfaceRef(3),
                    sense: Sense::Forward,
                    loops: vec![mk_loop(&[
                        (2, Sense::Reversed),
                        (10, Sense::Forward),
                        (6, Sense::Forward),
                        (11, Sense::Reversed),
                    ])],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: b.id(),
                    surface: SurfaceRef(4),
                    sense: Sense::Forward,
                    loops: vec![mk_loop(&[
                        (9, Sense::Forward),
                        (5, Sense::Forward),
                        (10, Sense::Reversed),
                        (1, Sense::Reversed),
                    ])],
                    domain,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: b.id(),
                    surface: SurfaceRef(5),
                    sense: Sense::Reversed,
                    loops: vec![mk_loop(&[
                        (8, Sense::Reversed),
                        (3, Sense::Reversed),
                        (11, Sense::Forward),
                        (7, Sense::Forward),
                    ])],
                    domain,
                    tolerance: Tolerance::default(),
                },
            ],
        }],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: Tolerance::default(),
    }
}

pub(super) fn open_curved_revolution_sheet() -> Body {
    let mut b = Builder::new();
    let z_axis = Vector3::new(0.0, 0.0, 1.0);
    let gen0 = NurbsCurve::new(
        2,
        vec![
            Point3::new(4.0, 0.0, 0.0),
            Point3::new(7.0, 0.0, 4.0),
            Point3::new(5.0, 0.0, 8.0),
        ],
        vec![1.0; 3],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("quadratic meridian");
    let gen1 = NurbsCurve::new(
        2,
        vec![
            Point3::new(-4.0, 0.0, 0.0),
            Point3::new(-7.0, 0.0, 4.0),
            Point3::new(-5.0, 0.0, 8.0),
        ],
        vec![1.0; 3],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .expect("quadratic meridian");
    let c_bot = CurveDef::arc(Point3::new(0.0, 0.0, 0.0), z_axis, 4.0, 0.0, PI);
    let c_top = CurveDef::arc(Point3::new(0.0, 0.0, 8.0), z_axis, 5.0, 0.0, PI);
    let p00 = c_bot.point_at(0.0);
    let p10 = c_bot.point_at(1.0);
    let p11 = c_top.point_at(1.0);
    let p01 = c_top.point_at(0.0);
    let verts: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let edgs: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let f = b.id();
    Body {
        kind: BodyKind::Sheet,
        id: b.id(),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: f,
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![
                        Coedge {
                            edge: edgs[0],
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: edgs[1],
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: edgs[2],
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                        Coedge {
                            edge: edgs[3],
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                }],
                domain: Some(Domain::new(0.0, PI, 0.0, 1.0)),
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![
            Edge {
                id: edgs[0],
                curve: CurveRef(0),
                vertices: [verts[0], verts[1]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: edgs[1],
                curve: CurveRef(1),
                vertices: [verts[1], verts[2]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: edgs[2],
                curve: CurveRef(2),
                vertices: [verts[3], verts[2]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: edgs[3],
                curve: CurveRef(3),
                vertices: [verts[0], verts[3]],
                tolerance: Tolerance::default(),
            },
        ],
        vertices: vec![
            Vertex {
                id: verts[0],
                point: p00,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: verts[1],
                point: p10,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: verts[2],
                point: p11,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: verts[3],
                point: p01,
                tolerance: Tolerance::default(),
            },
        ],
        surfaces: vec![SurfaceDef::revolution(
            Point3::new(0.0, 0.0, 0.0),
            z_axis,
            CurveDef::Nurbs(gen0.clone()),
        )],
        curves: vec![c_bot, CurveDef::Nurbs(gen1), c_top, CurveDef::Nurbs(gen0)],
        tolerance: Tolerance::default(),
    }
}

pub(super) fn open_nurbs_patch_sheet() -> Body {
    let mut b = Builder::new();
    let control = vec![
        vec![
            Point3::new(-6.0, -6.0, 0.0),
            Point3::new(-6.0, -2.0, 2.5),
            Point3::new(-6.0, 2.0, -2.0),
            Point3::new(-6.0, 6.0, 0.5),
        ],
        vec![
            Point3::new(-2.0, -6.0, 2.0),
            Point3::new(-2.0, -2.0, 4.5),
            Point3::new(-2.0, 2.0, 0.5),
            Point3::new(-2.0, 6.0, 2.5),
        ],
        vec![
            Point3::new(2.0, -6.0, -2.0),
            Point3::new(2.0, -2.0, 0.5),
            Point3::new(2.0, 2.0, 4.0),
            Point3::new(2.0, 6.0, -1.0),
        ],
        vec![
            Point3::new(6.0, -6.0, 0.5),
            Point3::new(6.0, -2.0, -1.5),
            Point3::new(6.0, 2.0, 2.5),
            Point3::new(6.0, 6.0, 0.0),
        ],
    ];
    let knots = vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    let patch = NurbsSurface::new(
        3,
        3,
        control.clone(),
        vec![vec![1.0; 4]; 4],
        knots.clone(),
        knots.clone(),
    )
    .expect("bicubic nurbs surface");
    let c_u0 = CurveDef::Nurbs(
        NurbsCurve::new(3, control[0].clone(), vec![1.0; 4], knots.clone()).expect("u0 edge"),
    );
    let c_u1 = CurveDef::Nurbs(
        NurbsCurve::new(3, control[3].clone(), vec![1.0; 4], knots.clone()).expect("u1 edge"),
    );
    let v0_pts: Vec<Point3> = (0..4).map(|i| control[i][0]).collect();
    let v1_pts: Vec<Point3> = (0..4).map(|i| control[i][3]).collect();
    let c_v0 =
        CurveDef::Nurbs(NurbsCurve::new(3, v0_pts, vec![1.0; 4], knots.clone()).expect("v0"));
    let c_v1 = CurveDef::Nurbs(NurbsCurve::new(3, v1_pts, vec![1.0; 4], knots).expect("v1"));
    let p00 = control[0][0];
    let p10 = control[3][0];
    let p11 = control[3][3];
    let p01 = control[0][3];
    let verts: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let edgs: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let f = b.id();
    Body {
        kind: BodyKind::Sheet,
        id: b.id(),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![Face {
                id: f,
                surface: SurfaceRef(0),
                sense: Sense::Forward,
                loops: vec![Loop {
                    internal: false,
                    split: None,
                    coedges: vec![
                        Coedge {
                            edge: edgs[0],
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: edgs[1],
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: edgs[2],
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                        Coedge {
                            edge: edgs[3],
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                }],
                domain: None,
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![
            Edge {
                id: edgs[0],
                curve: CurveRef(0),
                vertices: [verts[0], verts[1]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: edgs[1],
                curve: CurveRef(1),
                vertices: [verts[1], verts[2]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: edgs[2],
                curve: CurveRef(2),
                vertices: [verts[3], verts[2]],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: edgs[3],
                curve: CurveRef(3),
                vertices: [verts[0], verts[3]],
                tolerance: Tolerance::default(),
            },
        ],
        vertices: vec![
            Vertex {
                id: verts[0],
                point: p00,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: verts[1],
                point: p10,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: verts[2],
                point: p11,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: verts[3],
                point: p01,
                tolerance: Tolerance::default(),
            },
        ],
        surfaces: vec![SurfaceDef::nurbs(patch)],
        curves: vec![c_v0, c_u1, c_v1, c_u0],
        tolerance: Tolerance::default(),
    }
}
