//! Analytic and quadric `SurfaceDef` fixture body constructors.

use std::f64::consts::{PI, TAU};

use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop,
    Point3, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

pub(super) fn open_plane_sheet() -> Body {
    let mut b = Builder::new();
    let pts = [
        Point3::new(-8.0, -5.0, 0.0),
        Point3::new(8.0, -5.0, 0.0),
        Point3::new(8.0, 5.0, 0.0),
        Point3::new(-8.0, 5.0, 0.0),
    ];
    let v: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let e: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let f = b.id();
    let vertices: Vec<Vertex> = v
        .iter()
        .zip(pts)
        .map(|(&id, point)| Vertex {
            id,
            point,
            tolerance: Tolerance::default(),
        })
        .collect();
    let curves: Vec<CurveDef> = (0..4)
        .map(|i| CurveDef::line(pts[i], pts[(i + 1) % 4]))
        .collect();
    let edges: Vec<Edge> = (0..4)
        .map(|i| Edge {
            id: e[i],
            curve: CurveRef(i),
            vertices: [v[i], v[(i + 1) % 4]],
            tolerance: Tolerance::default(),
        })
        .collect();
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
                    coedges: e
                        .into_iter()
                        .map(|edge| Coedge {
                            edge,
                            sense: Sense::Forward,
                            pcurve: None,
                        })
                        .collect(),
                }],
                domain: None,
                tolerance: Tolerance::default(),
            }],
        }],
        edges,
        vertices,
        surfaces: vec![SurfaceDef::plane(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
        )],
        curves,
        tolerance: Tolerance::default(),
    }
}

pub(super) fn open_arc_surface_sheet(cone: bool) -> Body {
    let mut b = Builder::new();
    let r_low = 6.0;
    let r_high = if cone { 3.0 } else { 6.0 };
    let z_low = 0.0;
    let z_high = 10.0;
    let z_axis = Vector3::new(0.0, 0.0, 1.0);
    let c_low = CurveDef::arc(Point3::new(0.0, 0.0, z_low), z_axis, r_low, 0.0, PI);
    let c_high = CurveDef::arc(Point3::new(0.0, 0.0, z_high), z_axis, r_high, 0.0, PI);
    let p_l0 = c_low.point_at(0.0);
    let p_l1 = c_low.point_at(1.0);
    let p_h0 = c_high.point_at(0.0);
    let p_h1 = c_high.point_at(1.0);
    let v: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let e: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let f = b.id();
    let surface = if cone {
        SurfaceDef::cone(Point3::new(0.0, 0.0, 20.0), z_axis, 0.3)
    } else {
        SurfaceDef::cylinder(Point3::new(0.0, 0.0, 0.0), z_axis, r_low)
    };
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
        surfaces: vec![surface],
        curves: vec![
            c_low,
            CurveDef::line(p_l1, p_h1),
            c_high,
            CurveDef::line(p_l0, p_h0),
        ],
        tolerance: Tolerance::default(),
    }
}

pub(super) fn closed_sphere_ball(radius: f64) -> Body {
    let mut b = Builder::new();
    let centre = Point3::new(0.0, 0.0, 0.0);
    let v_eq = b.id();
    let e_eq = b.id();
    let f0 = b.id();
    let f1 = b.id();
    Body {
        kind: BodyKind::Solid,
        id: b.id(),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    id: f0,
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            edge: e_eq,
                            sense: Sense::Forward,
                            pcurve: None,
                        }],
                    }],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: f1,
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![Coedge {
                            edge: e_eq,
                            sense: Sense::Reversed,
                            pcurve: None,
                        }],
                    }],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
            ],
        }],
        edges: vec![Edge {
            id: e_eq,
            curve: CurveRef(0),
            vertices: [v_eq, v_eq],
            tolerance: Tolerance::default(),
        }],
        vertices: vec![Vertex {
            id: v_eq,
            point: Point3::new(radius, 0.0, 0.0),
            tolerance: Tolerance::default(),
        }],
        surfaces: vec![SurfaceDef::sphere(centre, radius)],
        curves: vec![CurveDef::circle(
            centre,
            Vector3::new(0.0, 0.0, 1.0),
            radius,
        )],
        tolerance: Tolerance::default(),
    }
}

pub(super) fn open_spherical_cap(radius: f64, z_cut: f64) -> Body {
    let mut b = Builder::new();
    let rim_r = (radius * radius - z_cut * z_cut).sqrt();
    let v = b.id();
    let e = b.id();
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
                loops: vec![Loop::outer(vec![Coedge {
                    edge: e,
                    sense: Sense::Forward,
                    pcurve: None,
                }])],
                domain: None,
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![Edge {
            id: e,
            curve: CurveRef(0),
            vertices: [v, v],
            tolerance: Tolerance::default(),
        }],
        vertices: vec![Vertex {
            id: v,
            point: Point3::new(rim_r, 0.0, z_cut),
            tolerance: Tolerance::default(),
        }],
        surfaces: vec![SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), radius)],
        curves: vec![CurveDef::circle(
            Point3::new(0.0, 0.0, z_cut),
            Vector3::new(0.0, 0.0, 1.0),
            rim_r,
        )],
        tolerance: Tolerance::default(),
    }
}

pub(super) fn closed_torus_body(major: f64, minor: f64) -> Body {
    let mut b = Builder::new();
    let v = b.id();
    let e = b.id();
    let f = b.id();
    Body {
        kind: BodyKind::Solid,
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
                            edge: e,
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                        Coedge {
                            edge: e,
                            sense: Sense::Reversed,
                            pcurve: None,
                        },
                    ],
                }],
                domain: Some(Domain::new(0.0, TAU, 0.0, TAU)),
                tolerance: Tolerance::default(),
            }],
        }],
        edges: vec![Edge {
            id: e,
            curve: CurveRef(0),
            vertices: [v, v],
            tolerance: Tolerance::default(),
        }],
        vertices: vec![Vertex {
            id: v,
            point: Point3::new(major + minor, 0.0, 0.0),
            tolerance: Tolerance::default(),
        }],
        surfaces: vec![SurfaceDef::torus(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            major,
            minor,
        )],
        curves: vec![CurveDef::circle(
            Point3::new(0.0, 0.0, 0.0),
            Vector3::new(0.0, 0.0, 1.0),
            major + minor,
        )],
        tolerance: Tolerance::default(),
    }
}

pub(super) fn open_torus_patch(major: f64, minor: f64) -> Body {
    let mut b = Builder::new();
    let z_axis = Vector3::new(0.0, 0.0, 1.0);
    let (u0, u1) = (0.2, PI - 0.2);
    let (v0, v1) = (-1.1, 1.1);
    let torus_pt = |u: f64, v: f64| {
        let r = major + minor * v.cos();
        Point3::new(r * u.cos(), r * u.sin(), minor * v.sin())
    };
    let p00 = torus_pt(u0, v0);
    let p10 = torus_pt(u1, v0);
    let p11 = torus_pt(u1, v1);
    let p01 = torus_pt(u0, v1);
    let verts: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let edgs: Vec<EntityId> = (0..4).map(|_| b.id()).collect();
    let f = b.id();

    let ring_c0 = CurveDef::arc_between(
        Point3::new(0.0, 0.0, minor * v0.sin()),
        z_axis,
        major + minor * v0.cos(),
        p00,
        p10,
        true,
    );
    let ring_c1 = CurveDef::arc_between(
        Point3::new(0.0, 0.0, minor * v1.sin()),
        z_axis,
        major + minor * v1.cos(),
        p01,
        p11,
        true,
    );
    let tube_n0 = Vector3::new(-u0.sin(), u0.cos(), 0.0);
    let tube_n1 = Vector3::new(-u1.sin(), u1.cos(), 0.0);
    let tube_c0 = CurveDef::arc_between(
        Point3::new(major * u0.cos(), major * u0.sin(), 0.0),
        tube_n0,
        minor,
        p01,
        p00,
        true,
    );
    let tube_c1 = CurveDef::arc_between(
        Point3::new(major * u1.cos(), major * u1.sin(), 0.0),
        tube_n1,
        minor,
        p10,
        p11,
        true,
    );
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
                            sense: Sense::Forward,
                            pcurve: None,
                        },
                    ],
                }],
                domain: Some(Domain::new(u0, u1, v0, v1)),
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
                vertices: [verts[3], verts[0]],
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
        surfaces: vec![SurfaceDef::torus(
            Point3::new(0.0, 0.0, 0.0),
            z_axis,
            major,
            minor,
        )],
        curves: vec![ring_c0, tube_c1, ring_c1, tube_c0],
        tolerance: Tolerance::default(),
    }
}

pub(super) fn closed_elliptical_prism(major: f64, minor: f64, height: f64) -> Body {
    let mut b = Builder::new();
    let ellipse_at = |z: f64| CurveDef::Ellipse {
        centre: Point3::new(0.0, 0.0, z),
        normal: Vector3::new(0.0, 0.0, 1.0),
        x_axis: Vector3::new(1.0, 0.0, 0.0),
        major,
        minor,
        start: 0.0,
        span: TAU,
    };
    let v0 = b.id();
    let v1 = b.id();
    let e0 = b.id();
    let e1 = b.id();
    let f_bot = b.id();
    let f_top = b.id();
    let f_wall = b.id();
    Body {
        kind: BodyKind::Solid,
        id: b.id(),
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    id: f_bot,
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop::outer(vec![Coedge {
                        edge: e0,
                        sense: Sense::Reversed,
                        pcurve: None,
                    }])],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: f_top,
                    surface: SurfaceRef(1),
                    sense: Sense::Forward,
                    loops: vec![Loop::outer(vec![Coedge {
                        edge: e1,
                        sense: Sense::Forward,
                        pcurve: None,
                    }])],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: f_wall,
                    surface: SurfaceRef(2),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: vec![
                            Coedge {
                                edge: e0,
                                sense: Sense::Forward,
                                pcurve: None,
                            },
                            Coedge {
                                edge: e1,
                                sense: Sense::Reversed,
                                pcurve: None,
                            },
                        ],
                    }],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
            ],
        }],
        edges: vec![
            Edge {
                id: e0,
                curve: CurveRef(0),
                vertices: [v0, v0],
                tolerance: Tolerance::default(),
            },
            Edge {
                id: e1,
                curve: CurveRef(1),
                vertices: [v1, v1],
                tolerance: Tolerance::default(),
            },
        ],
        vertices: vec![
            Vertex {
                id: v0,
                point: Point3::new(major, 0.0, 0.0),
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: v1,
                point: Point3::new(major, 0.0, height),
                tolerance: Tolerance::default(),
            },
        ],
        surfaces: vec![
            SurfaceDef::plane(Point3::new(0.0, 0.0, 0.0), Vector3::new(0.0, 0.0, -1.0)),
            SurfaceDef::plane(Point3::new(0.0, 0.0, height), Vector3::new(0.0, 0.0, 1.0)),
            SurfaceDef::Extrusion {
                generator: Box::new(ellipse_at(0.0)),
                direction: Vector3::new(0.0, 0.0, 1.0),
            },
        ],
        curves: vec![ellipse_at(0.0), ellipse_at(height)],
        tolerance: Tolerance::default(),
    }
}
