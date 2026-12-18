//! Deterministic synthetic B-Rep geometry builders for the offline STEP corpus.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use cadio_kernel::pcurve;
use cadio_kernel::surface_eval::SurfaceEval;
use cadio_kernel::{Limit, extrude};
use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop,
    NurbsSurface, Plane, Point2, Point3, Profile, Segment, Sense, Shell, SurfaceDef, SurfaceRef,
    Tolerance, Turn, Vector3, Vertex,
};

pub(crate) fn synth_box(w: f64, h: f64, d: f64) -> Result<Body, String> {
    extrude(
        &Profile::rectangle(w, h),
        Limit::offset(d * 0.5),
        Limit::offset(d * 0.5),
        Tolerance::default(),
    )
    .map_err(|e| format!("box({w},{h},{d}): {e}"))
}

pub(crate) fn synth_cylinder(r: f64, h: f64) -> Result<Body, String> {
    extrude(
        &Profile::circle(r),
        Limit::offset(h * 0.5),
        Limit::offset(h * 0.5),
        Tolerance::default(),
    )
    .map_err(|e| format!("cylinder({r},{h}): {e}"))
}

pub(crate) fn synth_sphere_ball(radius: f64) -> Body {
    let centre = Point3::new(0.0, 0.0, 0.0);
    let mut body = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(1),
        tolerance: Tolerance::for_scale(radius),
        sweep: None,
        shells: vec![Shell::default()],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![SurfaceDef::Sphere { centre, radius }],
        curves: Vec::new(),
    };
    let vertex = EntityId::new(2);
    body.vertices.push(Vertex {
        id: vertex,
        point: Point3::new(radius, 0.0, 0.0),
        tolerance: body.tolerance,
    });
    body.curves.push(CurveDef::Circle {
        centre,
        normal: Vector3::new(0.0, 0.0, 1.0),
        radius,
        start: 0.0,
        span: TAU,
    });
    let edge = EntityId::new(3);
    body.edges.push(Edge {
        id: edge,
        curve: CurveRef(0),
        vertices: [vertex, vertex],
        tolerance: body.tolerance,
    });
    for (index, sense) in [Sense::Forward, Sense::Reversed].into_iter().enumerate() {
        body.shells[0].faces.push(Face {
            id: EntityId::new(10 + index as u64),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![Coedge {
                    pcurve: None,
                    edge,
                    sense,
                }],
            }],
            domain: None,
            tolerance: body.tolerance,
        });
    }
    pcurve::fill_pcurves(&mut body);
    body
}

pub(crate) fn synth_hemisphere(radius: f64) -> Body {
    let z_axis = Vector3::new(0.0, 0.0, 1.0);
    let tol = Tolerance::for_scale(radius);
    let v_eq = Vertex {
        id: EntityId::new(1),
        point: Point3::new(radius, 0.0, 0.0),
        tolerance: tol,
    };
    let eq_edge = Edge {
        id: EntityId::new(2),
        curve: CurveRef(0),
        vertices: [v_eq.id, v_eq.id],
        tolerance: tol,
    };
    let mut body = Body {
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
                    tolerance: tol,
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
                    tolerance: tol,
                },
            ],
        }],
        edges: vec![eq_edge],
        vertices: vec![v_eq],
        surfaces: vec![
            SurfaceDef::sphere(Point3::new(0.0, 0.0, 0.0), radius),
            SurfaceDef::Plane {
                origin: Point3::new(0.0, 0.0, 0.0),
                normal: Vector3::new(0.0, 0.0, -1.0),
            },
        ],
        curves: vec![CurveDef::circle(Point3::new(0.0, 0.0, 0.0), z_axis, radius)],
        tolerance: tol,
    };
    pcurve::fill_pcurves(&mut body);
    body
}

pub(crate) fn synth_torus(major: f64, minor: f64) -> Body {
    let centre = Point3::new(0.0, 0.0, 0.0);
    let axis = Vector3::new(0.0, 0.0, 1.0);
    let tolerance = Tolerance::for_scale(major + minor);
    let at = |u: f64, v: f64| -> Point3 {
        centre
            + Vector3::new(u.cos(), u.sin(), 0.0) * (major + minor * v.cos())
            + axis * (minor * v.sin())
    };
    let arc = |curve_centre: Point3,
               normal: Vector3,
               radius: f64,
               from: Point3,
               middle: Point3,
               to: Point3|
     -> CurveDef {
        let start = CurveDef::angle_of(curve_centre, normal, from);
        let end = CurveDef::angle_of(curve_centre, normal, to);
        let mut span = end - start;
        while span <= 0.0 {
            span += TAU;
        }
        let candidate = CurveDef::Circle {
            centre: curve_centre,
            normal,
            radius,
            start,
            span,
        };
        if candidate.point_at(0.5).distance(middle) <= radius * 1e-6 {
            candidate
        } else {
            CurveDef::Circle {
                centre: curve_centre,
                normal,
                radius,
                start,
                span: span - TAU,
            }
        }
    };
    let surface = SurfaceDef::torus(centre, axis, major, minor);
    let (turn, roll) = surface
        .invert(at(0.0, 0.0), None, 1e-9)
        .unwrap_or((0.0, 0.0));

    let mut body = Body {
        id: EntityId::new(1),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell::default()],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: vec![surface],
        curves: Vec::new(),
        tolerance,
    };

    let mut grid_v = [[EntityId::new(0); 4]; 2];
    for (vi, &v) in [0.0, PI].iter().enumerate() {
        for (ui, slot) in grid_v[vi].iter_mut().enumerate() {
            let u = ui as f64 * FRAC_PI_2;
            let id = EntityId::new(100 + (vi * 4 + ui) as u64);
            body.vertices.push(Vertex {
                id,
                point: at(u, v),
                tolerance,
            });
            *slot = id;
        }
    }

    let mut next_edge = 200u64;
    let mut push_edge = |curve: CurveDef, v0: EntityId, v1: EntityId| -> EntityId {
        let c_ref = CurveRef(body.curves.len());
        body.curves.push(curve);
        let id = EntityId::new(next_edge);
        next_edge += 1;
        body.edges.push(Edge {
            id,
            curve: c_ref,
            vertices: [v0, v1],
            tolerance,
        });
        id
    };

    let mut az_outer = [EntityId::new(0); 4];
    let mut az_inner = [EntityId::new(0); 4];
    for ui in 0..4 {
        let u0 = ui as f64 * FRAC_PI_2;
        let u1 = (ui + 1) as f64 * FRAC_PI_2;
        let um = 0.5 * (u0 + u1);
        let ui_next = (ui + 1) % 4;
        az_outer[ui] = push_edge(
            arc(
                centre,
                axis,
                major + minor,
                at(u0, 0.0),
                at(um, 0.0),
                at(u1, 0.0),
            ),
            grid_v[0][ui],
            grid_v[0][ui_next],
        );
        az_inner[ui] = push_edge(
            arc(
                centre,
                axis,
                major - minor,
                at(u0, PI),
                at(um, PI),
                at(u1, PI),
            ),
            grid_v[1][ui],
            grid_v[1][ui_next],
        );
    }

    let mut mer_top = [EntityId::new(0); 4];
    let mut mer_bot = [EntityId::new(0); 4];
    for ui in 0..4 {
        let u = ui as f64 * FRAC_PI_2;
        let m_centre = centre + Vector3::new(u.cos(), u.sin(), 0.0) * major;
        let m_normal = Vector3::new(-u.sin(), u.cos(), 0.0);
        mer_top[ui] = push_edge(
            arc(
                m_centre,
                m_normal,
                minor,
                at(u, 0.0),
                at(u, FRAC_PI_2),
                at(u, PI),
            ),
            grid_v[0][ui],
            grid_v[1][ui],
        );
        mer_bot[ui] = push_edge(
            arc(
                m_centre,
                m_normal,
                minor,
                at(u, PI),
                at(u, 3.0 * FRAC_PI_2),
                at(u, TAU),
            ),
            grid_v[1][ui],
            grid_v[0][ui],
        );
    }

    let mut next_face = 300u64;
    for ui in 0..4 {
        let ui_next = (ui + 1) % 4;
        let u0 = turn + ui as f64 * FRAC_PI_2;
        let u1 = u0 + FRAC_PI_2;
        body.shells[0].faces.push(Face {
            id: EntityId::new(next_face),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![
                    Coedge {
                        edge: az_outer[ui],
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: mer_top[ui_next],
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: az_inner[ui],
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                    Coedge {
                        edge: mer_top[ui],
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                ],
            }],
            domain: Some(Domain::new(u0, u1, roll, roll + PI)),
            tolerance,
        });
        next_face += 1;

        body.shells[0].faces.push(Face {
            id: EntityId::new(next_face),
            surface: SurfaceRef(0),
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges: vec![
                    Coedge {
                        edge: az_inner[ui],
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: mer_bot[ui_next],
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: az_outer[ui],
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                    Coedge {
                        edge: mer_bot[ui],
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                ],
            }],
            domain: Some(Domain::new(u0, u1, roll + PI, roll + TAU)),
            tolerance,
        });
        next_face += 1;
    }

    pcurve::fill_pcurves(&mut body);
    body
}

pub(crate) fn polygon_profile(pts: &[(f64, f64)]) -> Profile {
    let segs = (0..pts.len())
        .map(|i| {
            let (x0, y0) = pts[i];
            let (x1, y1) = pts[(i + 1) % pts.len()];
            Segment::Line {
                from: Point2::new(x0, y0),
                to: Point2::new(x1, y1),
            }
        })
        .collect();
    Profile::from_segments(segs)
}

pub(crate) fn cw_circle_hole(cx: f64, cy: f64, radius: f64, sides: usize) -> Vec<Segment> {
    (0..sides)
        .map(|index| {
            let angle = |step: usize| {
                let turn = step as f64 / sides as f64 * TAU;
                Point2::new(cx + radius * turn.cos(), cy + radius * turn.sin())
            };
            Segment::Line {
                from: angle(sides - index),
                to: angle(sides - index - 1),
            }
        })
        .collect()
}

pub(crate) fn cw_rect_hole(cx: f64, cy: f64, w: f64, h: f64) -> Vec<Segment> {
    let hw = w * 0.5;
    let hh = h * 0.5;
    let pts = [
        Point2::new(cx - hw, cy - hh),
        Point2::new(cx - hw, cy + hh),
        Point2::new(cx + hw, cy + hh),
        Point2::new(cx + hw, cy - hh),
    ];
    (0..4)
        .map(|i| Segment::Line {
            from: pts[i],
            to: pts[(i + 1) % 4],
        })
        .collect()
}

pub(crate) fn rounded_square_profile(side: f64, radius: f64) -> Profile {
    let half = side * 0.5;
    let flat = half - radius;
    let arc = |centre: Point2, from: Point2, to: Point2| Segment::Arc {
        centre,
        radius,
        from,
        to,
        turn: Turn::Ccw,
    };
    let p = Point2::new;
    Profile::from_segments(vec![
        Segment::Line {
            from: p(-flat, -half),
            to: p(flat, -half),
        },
        arc(p(flat, -flat), p(flat, -half), p(half, -flat)),
        Segment::Line {
            from: p(half, -flat),
            to: p(half, flat),
        },
        arc(p(flat, flat), p(half, flat), p(flat, half)),
        Segment::Line {
            from: p(flat, half),
            to: p(-flat, half),
        },
        arc(p(-flat, flat), p(-flat, half), p(-half, flat)),
        Segment::Line {
            from: p(-half, flat),
            to: p(-half, -flat),
        },
        arc(p(-flat, -flat), p(-half, -flat), p(-flat, -half)),
    ])
}

pub(crate) fn rotated_square_profile(side: f64, angle_rad: f64) -> Profile {
    let h = side * 0.5;
    let corners = [(-h, -h), (h, -h), (h, h), (-h, h)];
    let (s, c) = angle_rad.sin_cos();
    let rot: Vec<(f64, f64)> = corners
        .iter()
        .map(|&(x, y)| (x * c - y * s, x * s + y * c))
        .collect();
    polygon_profile(&rot)
}

pub(crate) fn synth_nurbs_pillow(half: f64, rise: f64, center_weight: f64) -> Result<Body, String> {
    let patch = |bulge_sign: f64| -> Result<NurbsSurface, String> {
        let mut control = Vec::new();
        for i in 0..3 {
            let mut row = Vec::new();
            for j in 0..3 {
                let x = match i {
                    0 => -half,
                    2 => half,
                    _ => 0.0,
                };
                let y = match j {
                    0 => -half,
                    2 => half,
                    _ => 0.0,
                };
                let z = if i == 1 && j == 1 {
                    rise * bulge_sign
                } else {
                    0.0
                };
                row.push(Point3::new(x, y, z));
            }
            control.push(row);
        }
        let mut weights = vec![vec![1.0; 3]; 3];
        weights[1][1] = center_weight;
        NurbsSurface::new(
            2,
            2,
            control,
            weights,
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .map_err(|e| format!("nurbs pillow: {e}"))
    };

    let mut builder = Builder::new();
    let corners = [
        Point3::new(-half, -half, 0.0),
        Point3::new(half, -half, 0.0),
        Point3::new(half, half, 0.0),
        Point3::new(-half, half, 0.0),
    ];
    let vertices: Vec<Vertex> = corners
        .iter()
        .map(|&pt| Vertex {
            id: builder.id(),
            point: pt,
            tolerance: Tolerance::default(),
        })
        .collect();
    let mut curves = Vec::new();
    let mut edges = Vec::new();
    for i in 0..4 {
        let j = (i + 1) % 4;
        curves.push(CurveDef::line(vertices[i].point, vertices[j].point));
        edges.push(Edge {
            id: builder.id(),
            curve: CurveRef(i),
            vertices: [vertices[i].id, vertices[j].id],
            tolerance: Tolerance::default(),
        });
    }
    let forward: Vec<Coedge> = edges
        .iter()
        .map(|e| Coedge {
            edge: e.id,
            sense: Sense::Forward,
            pcurve: None,
        })
        .collect();
    let backward: Vec<Coedge> = edges
        .iter()
        .rev()
        .map(|e| Coedge {
            edge: e.id,
            sense: Sense::Reversed,
            pcurve: None,
        })
        .collect();
    let surfaces = vec![
        SurfaceDef::nurbs(patch(1.0)?),
        SurfaceDef::nurbs(patch(-1.0)?),
    ];
    let mut body = Body {
        id: builder.id(),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    id: builder.id(),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop::outer(forward)],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: builder.id(),
                    surface: SurfaceRef(1),
                    sense: Sense::Reversed,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: backward,
                    }],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
            ],
        }],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance: Tolerance::default(),
    };
    pcurve::fill_pcurves(&mut body);
    Ok(body)
}

pub(crate) fn synth_bicubic_pillow(half: f64, rise: f64) -> Result<Body, String> {
    let patch = |sign: f64| -> Result<NurbsSurface, String> {
        let mut control = Vec::new();
        for i in 0..4 {
            let u = -half + (2.0 * half) * (i as f64 / 3.0);
            let mut row = Vec::new();
            for j in 0..4 {
                let v = -half + (2.0 * half) * (j as f64 / 3.0);
                let z = if (i == 1 || i == 2) && (j == 1 || j == 2) {
                    rise * sign
                } else {
                    0.0
                };
                row.push(Point3::new(u, v, z));
            }
            control.push(row);
        }
        NurbsSurface::new(
            3,
            3,
            control,
            vec![vec![1.0; 4]; 4],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .map_err(|e| format!("bicubic pillow: {e}"))
    };

    let mut builder = Builder::new();
    let corners = [
        Point3::new(-half, -half, 0.0),
        Point3::new(half, -half, 0.0),
        Point3::new(half, half, 0.0),
        Point3::new(-half, half, 0.0),
    ];
    let vertices: Vec<Vertex> = corners
        .iter()
        .map(|&pt| Vertex {
            id: builder.id(),
            point: pt,
            tolerance: Tolerance::default(),
        })
        .collect();
    let mut curves = Vec::new();
    let mut edges = Vec::new();
    for i in 0..4 {
        let j = (i + 1) % 4;
        curves.push(CurveDef::line(vertices[i].point, vertices[j].point));
        edges.push(Edge {
            id: builder.id(),
            curve: CurveRef(i),
            vertices: [vertices[i].id, vertices[j].id],
            tolerance: Tolerance::default(),
        });
    }
    let forward: Vec<Coedge> = edges
        .iter()
        .map(|e| Coedge {
            edge: e.id,
            sense: Sense::Forward,
            pcurve: None,
        })
        .collect();
    let backward: Vec<Coedge> = edges
        .iter()
        .rev()
        .map(|e| Coedge {
            edge: e.id,
            sense: Sense::Reversed,
            pcurve: None,
        })
        .collect();
    let mut body = Body {
        id: builder.id(),
        kind: BodyKind::Solid,
        sweep: None,
        shells: vec![Shell {
            boundary: None,
            faces: vec![
                Face {
                    id: builder.id(),
                    surface: SurfaceRef(0),
                    sense: Sense::Forward,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: forward,
                    }],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
                Face {
                    id: builder.id(),
                    surface: SurfaceRef(1),
                    sense: Sense::Reversed,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: backward,
                    }],
                    domain: None,
                    tolerance: Tolerance::default(),
                },
            ],
        }],
        edges,
        vertices,
        surfaces: vec![
            SurfaceDef::nurbs(patch(1.0)?),
            SurfaceDef::nurbs(patch(-1.0)?),
        ],
        curves,
        tolerance: Tolerance::default(),
    };
    pcurve::fill_pcurves(&mut body);
    Ok(body)
}

pub(crate) fn plane_z(z: f64) -> Plane {
    Plane::new(
        Point3::new(0.0, 0.0, z),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
    )
}
